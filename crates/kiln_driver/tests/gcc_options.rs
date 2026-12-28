//! spec/driver.md "Options of a GCC driver's command" (WP-6144): with a GCC
//! driver as its program, a command may have GCC's code-generation options.
//! kiln does what some ask for, and reads, ignores and records the others. The
//! drivers here cannot run.

mod gcc_driver_file;
mod scratch;

use std::collections::HashMap;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use gcc_driver_file::{gcc_driver, install, installation, other_program};
use kiln_diag::SharedBuffer;
use kiln_driver::args::Args;
use kiln_driver::env::Environment;
use kiln_driver::exact_path::{ExactPathConfig, ExactPathEdit, ExactPathError, run_exact_path};
use kiln_driver::front_end::{FrontEndOptions, run_front_end, run_preprocess};
use kiln_driver::gcc_selection::gcc_selection;
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_source::WorkDir;
use scratch::{ScratchDir, scratch};

const X86: &str = "x86_64-linux-gnu";
const TABLE: &str = include_str!("../src/gcc_options.txt");
/// Its triple is the target of every command.
const TARGET: &str = "--target=x86_64-linux-gnu";

/// A directory with GCC 13 in `gcc` and an empty program `main.cpp`.
struct Host {
    _guard: ScratchDir,
    root: PathBuf,
    gxx: String,
    main: String,
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(|&w| w.to_owned()).collect()
}

fn host(name: &str) -> Host {
    let guard = scratch(name);
    let root = fs::canonicalize(&*guard).unwrap();
    let gxx = root.join("gcc/bin/g++");
    install(&gxx, &gcc_driver("13.3.0", X86));
    installation(&root.join("gcc"), X86, "13", 13);
    let main = root.join("main.cpp");
    fs::write(&main, "int main() {}\n").unwrap();
    Host { _guard: guard, gxx: text(&gxx), main: text(&main), root }
}

/// The driver's status and standard error.
fn run(program: &str, words: &[&str]) -> (i32, String) {
    let (code, _, err) = output(program, words);
    (code, err)
}

/// The driver's status, standard output and standard error.
fn output(program: &str, words: &[&str]) -> (i32, String, String) {
    let (out, err) = (SharedBuffer::new(), SharedBuffer::new());
    let io = Io {
        stdout: Box::new(out.clone()),
        stderr: SharedWriter::new(err.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let code = run_as(program, &strings(words), io);
    (code, out.contents(), err.contents())
}

const LINKER: &str = "clang++-19";

fn have_linker() -> bool {
    let have = std::process::Command::new(LINKER).arg("--version").output().is_ok();
    if !have {
        eprintln!("skipping: no {LINKER}");
    }
    have
}

impl Host {
    /// Compiles `<name>.cpp` for this machine to an object file.
    fn object(&self, name: &str, words: &[&str]) -> String {
        let source = text(&self.root.join(format!("{name}.cpp")));
        let object = text(&self.root.join(format!("{name}.o")));
        let words = [words, &["-c", &source, "-o", &object]].concat();
        assert_eq!(run(&self.gxx, &words), (0, String::new()), "{words:?}");
        object
    }

    /// What the program made of `objects` prints.
    fn link_and_run(&self, objects: &[String]) -> String {
        let program = self.root.join("program");
        let mut link = std::process::Command::new(LINKER);
        let linked = link.args(objects).arg("-o").arg(&program).status().unwrap();
        assert!(linked.success(), "{objects:?}");
        let output = std::process::Command::new(&program).output().unwrap();
        assert!(output.status.success(), "{objects:?}: {:?}", output.status);
        String::from_utf8(output.stdout).unwrap()
    }

    /// Compiles the empty program without output.
    fn check(&self, program: &str, words: &[&str]) -> (i32, String) {
        run(program, &[&[TARGET, "-fsyntax-only", &*self.main], words].concat())
    }

    /// The options that a command of this host's `g++` ignores. All the
    /// others in it are known.
    fn ignored(&self, words: &[&str]) -> Vec<String> {
        let (code, err) = self.check(&self.gxx, words);
        assert_eq!((code, &*err), (0, ""), "{words:?}");
        Args::parse_as(&self.gxx, &strings(words)).gcc_ignored_options
    }
}

#[test]
fn a_database_of_gcc_13() {
    let host = host("gcc-options-database");
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let words = [level, "-fno-lifetime-dse"];
        assert_eq!(host.check(&host.gxx, &words), (0, String::new()));
        for program in ["kiln++", "clang++", "g++-not-there"] {
            let (code, err) = host.check(program, &words);
            assert_eq!(code, 1, "{program}");
            assert_eq!(err, format!("{program}: error: unknown argument: '-fno-lifetime-dse'\n"));
        }
    }
}

/// WP-6866: the command's program decides whether GCC-only settings
/// participate in the warning policy or the effective command.
#[test]
fn gcc_warning_names() {
    let host = host("gcc-warning-names");
    let inert = [
        "-Wmaybe-uninitialized",
        "-Wno-maybe-uninitialized",
        "-Werror=maybe-uninitialized",
        "-Wno-error=maybe-uninitialized",
        "-Wno-made-up",
        "-Wno-error=made-up",
        "-Wstringop-overflow=2",
        "-frecord-gcc-switches",
        "-fno-record-gcc-switches",
        "-fimplement-inlines",
        "-fno-implement-inlines",
    ];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let words = [&["-Werror"][..], &inert, &[level]].concat();
        assert_eq!(host.ignored(&words), inert);
        let args = Args::parse_as(&host.gxx, &strings(&words));
        assert_eq!(args.argv, ["-Werror", level]);
        assert_eq!(args.diag_args, ["-Werror"]);
        for flag in inert {
            let (code, err) = host.check("clang++", &[level, "-Werror", flag]);
            assert_eq!(code, 1, "{flag}: {err}");
            assert!(
                err.contains("unknown warning option") || err.contains("unknown argument"),
                "{err}"
            );
        }
        for pass in ["-Xclang", "-Xpreprocessor"] {
            let (code, err) = host.check(&host.gxx, &[level, "-Werror", pass, "-Wno-made-up"]);
            assert_eq!(code, 1);
            assert!(err.contains("unknown warning option"), "{err}");
        }
    }
    let words = [
        "-Wno-made-up",
        "--param",
        "inline-unit-growth=40",
        "-Werror=maybe-uninitialized",
        "-frecord-gcc-switches",
    ];
    let args = Args::parse_as(&host.gxx, &strings(&words));
    assert_eq!(
        args.gcc_ignored_options,
        [words[0], "--param inline-unit-growth=40", words[3], words[4]]
    );
    assert_eq!(args.gcc_ignored_words, [0, 1, 2, 3, 4]);
    assert!(args.argv.is_empty());
}

#[test]
fn gcc_warning_names_from_other_languages() {
    let host = host("gcc-warning-languages");
    let gcc = host.root.join("gcc/bin/gcc");
    install(&gcc, &gcc_driver("13.3.0", X86));
    let main = host.root.join("main.c");
    fs::write(&main, "int *p; void *v; void f(void) { p = v; }\n").unwrap();
    let flags = ["-Wold-style-declaration", "-Werror=discarded-qualifiers"];
    let main = text(&main);
    let words = [&[TARGET, "-fsyntax-only", &main][..], &flags].concat();
    assert_eq!(output(&text(&gcc), &words), (0, String::new(), String::new()));
    for name in ["old-style-declaration", "discarded-qualifiers", "tabs", "case-enum"] {
        for prefix in ["-W", "-Wno-", "-Werror=", "-Wno-error="] {
            let flag = format!("{prefix}{name}");
            assert_eq!(host.ignored(&["-Werror", &flag]), [flag]);
        }
    }
}

#[test]
fn gcc_unlisted_positive_warnings_keep_the_diagnostic_policy() {
    let host = host("gcc-warning-unknown");
    for flag in
        ["-Wmade-up", "-Werror=made-up", "-Wmudflap", "-Wargument-mismatch", "-Wmaybe-uninitialize"]
    {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let (code, err) = host.check(&host.gxx, &[level, flag]);
            assert_eq!(code, 0, "{err}");
            assert!(err.contains(&format!("warning: unknown warning option '{flag}'")), "{err}");
            let (code, err) = host.check(&host.gxx, &[level, "-Werror", flag]);
            assert_eq!(code, 1, "{err}");
            assert!(err.contains(&format!("error: unknown warning option '{flag}'")), "{err}");
            for other in ["-w", "-Wno-unknown-warning-option"] {
                assert_eq!(host.check(&host.gxx, &[level, other, flag]), (0, String::new()));
            }
        }
    }
}

#[test]
fn gcc_keeps_diagnostic_switches_and_aliases() {
    let host = host("gcc-diagnostic-switches");
    for word in [
        "-Wfatal-errors",
        "-Wno-fatal-errors",
        "-Wformat=0",
        "-Werror-implicit-function-declaration",
        "-Wsystem-headers",
    ] {
        let args = Args::parse_as(&host.gxx, &strings(&[word]));
        assert!(args.errors.is_empty(), "{word}: {:?}", args.errors);
        assert_eq!(args.diag_args, [word]);
    }
}

#[test]
fn gcc_preserves_warning_controls() {
    let host = host("gcc-warning-controls");
    fs::write(&host.main, "void f() { int unused; }\n").unwrap();
    let flags = ["-Werror", "-Wunused-variable", "-Wno-error=maybe-uninitialized", "-Wno-made-up"];
    let (code, err) = host.check(&host.gxx, &flags);
    assert_eq!(code, 1);
    assert!(err.contains("error: unused variable"), "{err}");
    assert!(!err.contains("unknown warning option"), "{err}");
    let (code, err) =
        host.check(&host.gxx, &[&flags[..], &["-Wno-error=unused-variable"]].concat());
    assert_eq!(code, 0);
    assert!(err.contains("warning: unused variable"), "{err}");
    assert_eq!(
        host.check(&host.gxx, &[&flags[..], &["-Wno-unused-variable"]].concat()),
        (0, String::new())
    );
    // The compatibility option may follow the group, and a response file
    // has the same effect as direct options.
    let rsp = host.root.join("warnings.rsp");
    fs::write(&rsp, "-Werror -Wno-error=maybe-uninitialized -Wno-made-up").unwrap();
    assert_eq!(host.check(&host.gxx, &[&format!("@{}", rsp.display())]), (0, String::new()));
    let check = |level| host.check(&host.gxx, &["-Wopenmp-future", level]);
    assert_eq!(check("-fclang-compat=22"), (0, String::new()));
    let (code, err) = check("-fclang-compat=19");
    assert_eq!(code, 0);
    assert!(err.contains("warning: unknown warning option '-Wopenmp-future'"), "{err}");
}

#[test]
fn forms() {
    let host = host("gcc-options-forms");
    for words in [
        &["-ftree-dse"][..],
        &["-fno-tree-dse"],
        &["-fipa-pta", "-fno-ipa-pta", "-fipa-pta"],
        &["-minline-all-stringops", "-mno-inline-all-stringops", "-mstringop-strategy=libcall"],
        &["--param=inline-unit-growth=40", "--param=max-inline-insns-auto=5"],
        &["-fmalloc-dce=2", "-ftoplevel-reorder"],
        &["-fno-isolate-erroneous-paths-attribute", "-fno-keep-gc-roots-live"],
        &["-ftree-dce", "-finline-atomics", "-fno-aggressive-loop-optimizations"],
        // They do not change what `-falign-functions=<n>` asks for.
        &["-falign-functions", "-fno-align-functions"],
    ] {
        assert_eq!(host.ignored(words), words);
    }
    // The value of `--param` as the next word is consumed.
    let words =
        ["-fgcse", "--param", "inline-unit-growth=40", "--param=inline-unit-growth=41", "-fweb"];
    let expected =
        ["-fgcse", "--param inline-unit-growth=40", "--param=inline-unit-growth=41", "-fweb"];
    assert_eq!(host.ignored(&words), expected);
}

/// The text with a GCC driver as the program is the one without.
#[test]
fn still_unknown() {
    let host = host("gcc-options-unknown");
    for option in [
        // GCC has no such spelling.
        "-fno-lifetime-dse=1",
        "-flifetime-dse=",
        "-flifetime-ds",
        "-flifetime-dse2",
        "-fno-no-lifetime-dse",
        "-flifetime-dse=3",
        "-fno-stack-reuse",
        "-fstack-reuse",
        "-fstack-reuse=",
        "-fstack-reuse=named",
        "-mno-stringop-strategy=libcall",
        "--param=inline-unit-growth",
        "--param=inline-unit-growth=",
        "--param=not-a-parameter=1",
        "--param=",
        "-fnot-an-option",
        // GCC's options of the second kind: they change the program's
        // meaning, or what the front end sees.
        "-fnon-call-exceptions",
        "-fsignaling-nans",
        "-fsingle-precision-constant",
        "-fstrict-volatile-bitfields",
        "-fshort-wchar",
        "-fgnu-tm",
        "-fcx-method=stdc",
        "-fkeep-inline-functions",
        "--param=ssp-buffer-size=4",
        // A program can tell that kiln does not do what these ask for,
        // though another form or value of the name is ignored.
        "-fno-toplevel-reorder",
        "-fno-unit-at-a-time",
        "-fno-allocation-dce",
        "-fno-malloc-dce",
        "-fmalloc-dce=1",
        "-fno-tree-loop-distribute-patterns",
        "-fisolate-erroneous-paths-attribute",
        "-fisolate-erroneous-paths-dereference",
        "-fno-isolate-erroneous-paths-dereference",
        "-fkeep-gc-roots-live",
        "-fmin-function-alignment=16",
        "-flive-patching",
        "-flive-patching=inline-clone",
        "-flive-patching=inline-only-static",
        "-fno-inline-atomics",
        "-fno-tree-dce",
        // GCC refuses these values.
        "-falign-functions=64:x",
        "-falign-functions=8:7:6:5:4",
        "-malign-functions=17",
        // GCC lists these, and no rule takes them.
        "-mdefault",
        "-fno-live-patching",
    ] {
        let error = |program: &str| format!("{program}: error: unknown argument: '{option}'\n");
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            assert_eq!(host.check(&host.gxx, &[level, option]), (1, error("g++")));
            assert_eq!(host.check("clang++", &[level, option]), (1, error("clang++")));
        }
    }
    // The next word stays an input when the parameter is not in the table.
    let (_, err) = host.check(&host.gxx, &["--param", "not-a-parameter=1"]);
    assert_eq!(
        err,
        "g++: error: unknown argument: '--param'\n\
         g++: error: no such file or directory: 'not-a-parameter=1'\n"
    );
    // A word handed to the preprocessor is no value.
    let (_, err) = host.check(&host.gxx, &["--param", "-Wp,inline-unit-growth=4"]);
    assert_eq!(
        err,
        "g++: error: argument to '--param' is missing (expected 1 value)\n\
         g++: error: no such file or directory: 'inline-unit-growth=4'\n"
    );
    // At the end of the command the value is missing.
    let (_, err) = host.check(&host.gxx, &["--param"]);
    assert_eq!(err, "g++: error: argument to '--param' is missing (expected 1 value)\n");
    let (_, err) = host.check("clang++", &["--param"]);
    assert_eq!(err, "clang++: error: unknown argument: '--param'\n");
}

/// Options for the front end, the preprocessor and the assembler are not
/// GCC's driver options, and a response file's words are.
#[test]
fn forwarded_words() {
    let host = host("gcc-options-forwarded");
    for words in [
        &["-Xclang", "-fno-tree-dse"][..],
        &["-Wp,-fno-tree-dse"],
        &["-Xpreprocessor", "-fno-tree-dse"],
    ] {
        let (code, err) = host.check(&host.gxx, words);
        assert_eq!(code, 1, "{words:?}");
        assert_eq!(err, "g++: error: unknown argument: '-fno-tree-dse'\n", "{words:?}");
    }
    let assembler = ["-Wa,-fno-tree-dse", "-Xassembler", "-fno-tree-dse"];
    assert_eq!(Args::parse_as(&host.gxx, &strings(&assembler)).gcc_ignored_options, [""; 0]);

    let file = host.root.join("options.rsp");
    fs::write(&file, "-fgcse --param inline-unit-growth=40").unwrap();
    let at = format!("@{}", file.display());
    let (code, err) = host.check(&host.gxx, &[&at, "-fweb", "-v"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(lines(&err), ["-fgcse", "--param inline-unit-growth=40", "-fweb"]);
}

/// An option kiln knows keeps its meaning, also when the table has it or
/// another form of it.
#[test]
fn known_options_come_first() {
    let host = host("gcc-options-known");
    let known = [
        "-fno-tree-vectorize",
        "-ftree-slp-vectorize",
        "-fno-semantic-interposition",
        "-fno-omit-frame-pointer",
        "-momit-leaf-frame-pointer",
        "-mno-vzeroupper",
        "-fno-strict-aliasing",
        "-fno-inline",
        "-fno-math-errno",
        "-fwrapv",
        "-ffast-math",
    ];
    assert_eq!(host.ignored(&known), [""; 0]);
    let with = |program: &str| {
        let args = Args::parse_as(program, &strings(&known));
        (args.argv, args.codegen, args.fp, args.errors)
    };
    assert_eq!(format!("{:?}", with(&host.gxx)), format!("{:?}", with("clang++")));

    // clang's own error for GCC's spelling.
    for program in [&*host.gxx, "clang++"] {
        let (code, err) = host.check(program, &["-fno-trapv"]);
        assert_eq!(code, 1);
        let wanted = "unknown argument '-fno-trapv'; did you mean '-fno-wrapv'?";
        assert!(err.contains(wanted), "{err}");
    }
}

/// What `-v` adds for an option whose promise is not always kept.
const LIMIT: &str = "; see the limit in docs/KNOWN_ISSUES.md, \"Flags and attributes\"";

const LIMITED: [&str; 1] = ["-fno-aggressive-loop-optimizations"];

/// `-v`'s lines for the ignored options.
fn lines(verbose: &str) -> Vec<&str> {
    verbose
        .lines()
        .filter_map(|line| {
            let (option, rest) = line.strip_prefix("GCC option '")?.split_once('\'')?;
            let limit = rest.strip_prefix(" of the command's program read and ignored")?;
            let wanted = if LIMITED.contains(&option) { LIMIT } else { "" };
            assert_eq!(limit, wanted, "{option}");
            Some(option)
        })
        .collect()
}

#[test]
fn record() {
    let host = host("gcc-options-record");
    let words = ["-fgcse", "-O2", "--param", "inline-unit-growth=40", "-fno-tree-dse", "-fgcse"];
    let expected = ["-fgcse", "--param inline-unit-growth=40", "-fno-tree-dse", "-fgcse"];
    let (code, err) = host.check(&host.gxx, &[&words[..], &["-v"]].concat());
    assert_eq!(code, 0, "{err}");
    assert_eq!(lines(&err), expected);
    // No other line of `-v` changes.
    let (_, without) = host.check(&host.gxx, &["-O2", "-v"]);
    let rest: Vec<&str> = err.lines().filter(|l| !l.starts_with("GCC option '")).collect();
    assert_eq!(rest, without.lines().collect::<Vec<_>>());

    // Each option with a limit says so, and no other form does.
    let limits = [&LIMITED[..], &["-faggressive-loop-optimizations", "-v"]].concat();
    let (code, err) = host.check(&host.gxx, &limits);
    assert_eq!(code, 0, "{err}");
    assert_eq!(lines(&err), limits[..limits.len() - 1]);

    // `--version` says nothing about them.
    let version = output(&host.gxx, &["--version"]);
    assert!(version.1.starts_with("kiln"), "{version:?}");
    assert_eq!(output(&host.gxx, &["--version", "-fgcse"]), version);

    let command = |words: &[&str]| strings(&[&[TARGET, &*host.main], words].concat());
    let args = Args::parse_as(&host.gxx, &command(&words));
    assert_eq!(args.argv, command(&["-O2"]));
    let mut selection = gcc_selection(&args);
    assert_eq!(selection.ignored_options, expected);
    selection.ignored_options.clear();
    assert_eq!(selection, gcc_selection(&Args::parse_as(&host.gxx, &command(&["-O2"]))));
}

/// The library entries look for the program with their own environment and
/// directory, and in a launcher's command it is the compiler.
#[test]
fn the_program() {
    let host = host("gcc-options-program");
    install(&host.root.join("other/g++"), &other_program());
    install(&host.root.join("script/g++"), b"#!/bin/sh\n");
    install(&host.root.join("gcc/bin/compiler"), &gcc_driver("13.3.0", X86));
    symlink("bin/g++", host.root.join("gcc/mycxx")).unwrap();
    let ask = |program: &str, words: &[&str], path: &str| {
        let words =
            |mode: &str| strings(&[&[TARGET, mode, "-fno-tree-dse", &*host.main], words].concat());
        let options = || {
            let mut options = FrontEndOptions::default();
            options.environment = Environment::fixed([("PATH", path)]);
            options.working_directory = Some(host.root.clone());
            options.stderr = Some(SharedWriter::new(SharedBuffer::new()));
            options
        };
        let parsed = run_front_end(program, &words("-fsyntax-only"), options(), |fe| {
            fe.gcc.ignored_options.clone()
        });
        let parsed = parsed.unwrap().value;
        let read = run_preprocess(program, &words("-E"), options(), |unit| {
            unit.gcc.ignored_options.clone()
        });
        assert_eq!(read.unwrap().value, parsed);
        let args = Args::parse_command(
            program,
            &words("-c"),
            false,
            &Environment::fixed([("PATH", path)]),
            &WorkDir::at(&host.root).unwrap(),
        );
        let recorded = gcc_selection(&args).ignored_options;
        assert_eq!(recorded, parsed.clone().unwrap_or_default(), "{program}");
        parsed
    };
    let bin = text(&host.root.join("gcc/bin"));
    let ignored = Some(vec!["-fno-tree-dse".to_owned()]);
    assert_eq!(ask("g++", &[], &bin), ignored);
    assert_eq!(ask("gcc/bin/g++", &[], ""), ignored);
    // The name of the file it leads to is a GCC driver's.
    assert_eq!(ask("gcc/mycxx", &[], ""), ignored);
    // A GCC driver whose installation is not used.
    assert_eq!(ask("g++", &["--gcc-toolchain=/none"], &bin), ignored);

    assert_eq!(ask("g++", &[], ""), None);
    assert_eq!(ask("other/g++", &[], ""), None);
    assert_eq!(ask("script/g++", &[], ""), None);
    assert_eq!(ask("gcc/bin/compiler", &[], ""), None);

    let words = [&*host.gxx, TARGET, "-fsyntax-only", "-fno-tree-dse", &*host.main];
    assert_eq!(run("ccache", &words), (0, String::new()));
}

/// Two commands that differ only in ignored options share a precompiled
/// header, its snapshot too; an option that kiln knows still counts.
#[test]
fn a_pch_does_not_depend_on_them() {
    let host = host("gcc-options-pch");
    let header = text(&host.root.join("h.h"));
    fs::write(&header, "const int mark = 1;\n").unwrap();
    fs::write(&host.main, "static const int copy = mark;\n").unwrap();
    let pch = text(&host.root.join("h.pch"));
    // The snapshot's note in `-v`.
    let note = |options: &[&str], more: &[&str]| {
        let words = [&[TARGET, "-fkiln-pch-snapshot", "-v"], options, more].concat();
        let (code, err) = run(&host.gxx, &words);
        assert_eq!(code, 0, "{err}");
        let notes: Vec<&str> =
            err.lines().filter_map(|l| Some(l.split_once("': snapshot ")?.1)).collect();
        assert_eq!(notes.len(), 1, "{err}");
        notes[0].to_owned()
    };
    let write = ["-x", "c++-header", &*header, "-o", &*pch];
    let read = ["-include-pch", &*pch, "-fsyntax-only", &*host.main];
    let some = ["-fno-tree-dse", "--param", "inline-unit-growth=40"];
    let sets: [&[&str]; 3] = [&[], &some, &["-fgcse"]];
    let mut files = Vec::new();
    for writer in sets {
        assert_eq!(note(writer, &write), "written");
        files.push(fs::read(&pch).unwrap());
        for reader in sets {
            assert_eq!(note(reader, &read), "matches; restoring it", "{writer:?} {reader:?}");
        }
    }
    assert!(files.windows(2).all(|two| two[0] == two[1]));
    let words = [&[TARGET, "-fno-tree-dse", "-funsigned-char"], &read[..]].concat();
    let (code, err) = run(&host.gxx, &words);
    assert!(code == 1 && err.contains("signed char was enabled in precompiled file"), "{err}");
}

/// The scanner's `clang-context-hash`, which names what a module is built
/// with, for `words` after its format. The scanner is a process: it goes to
/// the directory of a database's entry.
fn scanned_hash(words: &[&str]) -> String {
    scanned_hash_with_input(words, "")
}

/// The same with `input` as the scanner's standard input.
fn scanned_hash_with_input(words: &[&str], input: &str) -> String {
    use std::io::Write as _;
    use std::process::Stdio;
    let mut scanner = std::process::Command::new(
        Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln-scan-deps"),
    );
    scanner.arg("-format=experimental-full").args(words);
    scanner.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = scanner.spawn().unwrap();
    child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
    let output = child.wait_with_output().unwrap();
    let err = String::from_utf8(output.stderr).unwrap();
    assert_eq!((output.status.code(), &*err), (Some(0), ""), "{words:?}");
    let out = String::from_utf8(output.stdout).unwrap();
    out.lines().find(|l| l.contains("\"clang-context-hash\"")).unwrap().to_owned()
}

/// That of this host's `g++` with `options`.
fn context_hash(host: &Host, options: &[&str]) -> String {
    scanned_hash(&[&["--", &*host.gxx, TARGET, "-c"], options, &[&*host.main]].concat())
}

#[test]
fn a_context_hash_does_not_depend_on_them() {
    let host = host("gcc-options-hash");
    let hash = |options: &[&str]| context_hash(&host, options);
    let without = hash(&["-O2"]);
    assert_eq!(hash(&["-fgcse", "-O2", "-fno-tree-dse", "-fgcse"]), without);
    assert_eq!(hash(&["--param", "inline-unit-growth=40", "-O2", "-fweb"]), without);
    assert_ne!(hash(&["-O1", "-fweb"]), without);
    // A response file counts by its words.
    let file = host.root.join("options.rsp");
    fs::write(&file, "-O2 -fgcse").unwrap();
    let at = format!("@{}", file.display());
    assert_eq!(hash(&[&at]), without);
    // In a compilation database too.
    let database = |options: &str| {
        let command = format!("{} {TARGET} -c {options} {}", host.gxx, host.main);
        let entry = format!(
            "[{{\"directory\": \"{}\", \"file\": \"{}\", \"command\": \"{command}\"}}]",
            host.root.display(),
            host.main
        );
        let path = host.root.join("compile_commands.json");
        fs::write(&path, entry).unwrap();
        scanned_hash(&["-compilation-database", &text(&path)])
    };
    assert_eq!(database(&at), database("-O2"));
    assert_ne!(database(&at), database("-O1"));
    // Behind a launcher.
    let launched = |options: &[&str]| {
        let command = ["--", "ccache", &*host.gxx, TARGET, "-DX=1"];
        scanned_hash(&[&command, options, &["-c", &*host.main]].concat())
    };
    assert_eq!(launched(&["-fgcse"]), launched(&[]));
    assert_ne!(launched(&["-DY"]), launched(&[]));

    // The value of another option can be spelled like one.
    for (name, value) in [("-fgcse", 1), ("-fweb", 2)] {
        fs::write(host.root.join(name), format!("#define A {value}\n")).unwrap();
    }
    fs::write(&host.main, "int main() { return A; }\n").unwrap();
    let include =
        |file: &str| hash(&["-I", &text(&host.root), "-include", file, "-fgcse", "-fweb"]);
    assert_ne!(include("-fgcse"), include("-fweb"));
    let with = |file: &str| hash(&["-I", &text(&host.root), "-include", file]);
    assert_eq!(include("-fgcse"), with("-fgcse"));
    // Words that become more, and words that become fewer.
    fs::write(&host.main, "int main() {}\n").unwrap();
    for moved in [&["-Wp,-DB,-DC"][..], &["-Xpreprocessor", "-DD"]] {
        assert_eq!(hash(&[moved, &["-fgcse", "-O2"]].concat()), hash(&[moved, &["-O2"]].concat()));
        assert_ne!(hash(&[moved, &["-fgcse", "-O1"]].concat()), hash(&[moved, &["-O2"]].concat()));
    }
}

/// The hash is of the words that the command was parsed from: a response
/// file on standard input cannot be read a second time.
#[cfg(unix)]
#[test]
fn a_context_hash_reads_a_response_file_once() {
    let host = host("gcc-options-hash-once");
    let without = context_hash(&host, &["-O2"]);
    let words = |options: &str| format!("{TARGET} -c {options} {}", host.main);
    let entry = format!(
        "[{{\"directory\": \"{}\", \"file\": \"{}\", \"arguments\": [\"{}\", \"@/dev/stdin\"]}}]",
        host.root.display(),
        host.main,
        host.gxx
    );
    let database = text(&host.root.join("compile_commands.json"));
    fs::write(&database, entry).unwrap();
    for command in [&["--", &*host.gxx, "@/dev/stdin"], &["-compilation-database", &*database][..]]
    {
        let hash = |options: &str| scanned_hash_with_input(command, &words(options));
        assert_eq!(hash("-O2"), without, "{command:?}");
        assert_eq!(hash("-fgcse -O2 --param inline-unit-growth=40"), without, "{command:?}");
        assert_ne!(hash("-fgcse -O1"), without, "{command:?}");
    }
}

/// `-fno-lifetime-dse` keeps the stores before an object's constructor and
/// those of its destructor: for a class's own allocation functions, for
/// storage the program gives, and for replaced global functions.
#[test]
fn stores_around_a_lifetime() {
    const COMMON: &str = r#"
        using size_t = decltype(sizeof 0);
        inline void *operator new(size_t, void *p) noexcept { return p; }
        extern "C" int printf(const char *, ...);
        extern "C" void *malloc(size_t);
        extern "C" void free(void *);
        struct Node { int kind, cleared, more[6]; Node(int k) { kind = k; }
                      static void *operator new(size_t n); };
        struct Dead { int pad[4], mark; Dead() { mark = 1; } ~Dead() { mark = 77; }
                      static void *operator new(size_t n);
                      static void *operator new(size_t, void *p) { return p; }
                      static void operator delete(void *p); };
        inline void *filled(size_t n) {
            int *p = (int *)malloc(n);
            for (size_t i = 0; i < n / 4; i++) p[i] = 5;
            return p;
        }
    "#;
    const USES: &str = r#"
        __attribute__((noinline)) void drop(Dead *d) { delete d; }
        __attribute__((noinline)) void end(Dead *d) { d->~Dead(); }
        struct Base { int flag, count; Base() { count++; } };
        struct Derived : Base { int z; Derived() { z = flag == 9 ? 1 : 2; } };
        template <class T> __attribute__((noinline)) T *make(int *p) {
            p[0] = 9;
            p[1] = 41;
            return new (p) T;
        }
        alignas(Dead) unsigned char buffer[sizeof(Dead)];
        int main() {
            Node *n = new Node(1);
            printf("%d %d %s\n", n->cleared, n->more[5], n->cleared == 5 ? "yes" : "no");
            drop(new Dead);
            int storage[16];
            Derived *d = make<Derived>(storage);
            printf("%d %d %d\n", d->flag, d->count, d->z);
            end(new (buffer) Dead);
            printf("%d\n", ((int *)buffer)[4]);
        }
    "#;
    const FUNCTIONS: &str = r#"
        void *Node::operator new(size_t n) { return filled(n); }
        void *Dead::operator new(size_t n) { return malloc(n); }
        void Dead::operator delete(void *p) { printf("%d\n", ((int *)p)[4]); free(p); }
    "#;
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-lifetime");
    let file = |name: &str| text(&host.root.join(name));
    // The allocation functions in the same file and in another one.
    fs::write(file("one.cpp"), [COMMON, FUNCTIONS, USES].concat()).unwrap();
    fs::write(file("two.cpp"), [COMMON, USES].concat()).unwrap();
    fs::write(file("more.cpp"), [COMMON, FUNCTIONS].concat()).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for optimize in ["-O1", "-O2", "-O3"] {
            for option in ["-fno-lifetime-dse", "-flifetime-dse=0"] {
                let words = [level, optimize, option];
                let more = host.object("more", &words);
                for objects in
                    [vec![host.object("one", &words)], vec![host.object("two", &words), more]]
                {
                    let output = host.link_and_run(&objects);
                    assert_eq!(output, "5 5 yes\n77\n9 42 1\n77\n", "{words:?} {objects:?}");
                }
            }
        }
    }
}

/// The same for a replaced global `operator new` and `operator delete`, in
/// the same file and in another one. `-flifetime-dse=1` promises only the
/// stores before the constructor.
#[test]
fn stores_around_a_replaced_functions_lifetime() {
    const COMMON: &str = r#"
        using size_t = decltype(sizeof 0);
        extern "C" int printf(const char *, ...);
        extern "C" void *malloc(size_t);
        extern "C" void free(void *);
        extern int mark;
    "#;
    const USES: &str = r#"
        struct Node { int kind, cleared, more[6]; Node(int k) { kind = k; } };
        struct Dead { int pad[4], mark; Dead() { mark = 1; } ~Dead() { mark = 77; } };
        __attribute__((noinline)) void drop(Dead *d) { delete d; }
        int main() {
            Node *n = new Node(1);
            printf("%d %d %s %d\n", n->cleared, n->more[5], n->cleared == 5 ? "yes" : "no",
                   n->cleared);
            Node *a = new Node[1]{2};
            printf("%d %d\n", a->kind, a->cleared);
            drop(new Dead);
            printf("%d\n", mark);
        }
    "#;
    const FUNCTIONS: &str = r"
        int mark;
        __attribute__((noinline)) void *operator new(size_t n) {
            int *p = (int *)malloc(n);
            for (size_t i = 0; i < n / 4; i++) p[i] = 5;
            return p;
        }
        void *operator new[](size_t n) { return operator new(n); }
        __attribute__((noinline)) void operator delete(void *p) noexcept {
            mark = ((int *)p)[4];
            free(p);
        }
        void operator delete(void *p, size_t) noexcept { operator delete(p); }
    ";
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-replaced");
    let file = |name: &str| text(&host.root.join(name));
    fs::write(file("one.cpp"), [COMMON, FUNCTIONS, USES].concat()).unwrap();
    fs::write(file("two.cpp"), [COMMON, USES].concat()).unwrap();
    fs::write(file("more.cpp"), [COMMON, FUNCTIONS].concat()).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for optimize in ["-O0", "-O1", "-O2", "-O3"] {
            for option in ["-fno-lifetime-dse", "-flifetime-dse=0", "-flifetime-dse=1"] {
                let words = [level, optimize, option];
                let more = host.object("more", &words);
                for objects in
                    [vec![host.object("one", &words)], vec![host.object("two", &words), more]]
                {
                    let printed = host.link_and_run(&objects);
                    let before = printed.strip_prefix("5 5 yes 5\n2 5\n");
                    let after = before.unwrap_or_else(|| panic!("{words:?} {objects:?} {printed}"));
                    if option != "-flifetime-dse=1" {
                        assert_eq!(after, "77\n", "{words:?} {objects:?}");
                    }
                }
            }
        }
    }
}

/// What the programs of [`STORAGE_PROGRAMS`] share.
const STORAGE: &str = r#"
    extern "C" int printf(const char *, ...);
    struct T {
        int v[8];
        T(int x) { for (int &i : v) i = x; }
        const int *p() const { return v; }
    };
    struct S : T { S(int x) : T(x) {} ~S() {} };
    __attribute__((noinline)) void use(const int *p) { asm volatile("" : : "r"(p) : "memory"); }
    const int *g;
    __attribute__((always_inline)) inline void inlined(int x, bool keep) {
        S s(x);
        if (keep) g = s.v;
        use(s.v);
    }
    __attribute__((always_inline)) inline void inlined_temporary(int x, bool keep) {
        const int *p = T(x).p();
        if (keep) g = p;
        use(p);
    }
    static void again(int x) { T t(x); use(t.v); }
    // No compiler sees which function this is, and nothing else hides
    // what the programs below read.
    void set(int *p, int x) { for (int i = 0; i < 8; i++) p[i] = x; }
    void (*volatile fill)(int *, int) = set;
    struct F { int v[8]; F(int x) { fill(v, x); } };
    __attribute__((always_inline)) inline void filled(int x, const int **p) {
        int v[8];
        fill(v, x);
        *p = v;
    }
    __attribute__((always_inline)) inline void hold(const F &f, const int **p) { *p = f.v; }
    __attribute__((always_inline)) inline void filled_temporary(int x, const int **p) {
        hold(F(x), p);
    }
"#;

/// A name, the body of `main`, what it prints, and whether
/// `-fstack-reuse=named_vars` is enough.
const STORAGE_PROGRAMS: [(&str, &str, &str, bool); 12] = [
    (
        "variable",
        "const int *p; { S s(7); use(p = s.v); } { T t(9); use(t.v); } printf(\"%d\\n\", p[3]);",
        "7\n",
        false,
    ),
    (
        "temporary",
        "const int *p = T(7).p(); use(p); const int *q = S(9).p(); use(q); \
         { T t(5); use(t.v); } printf(\"%d %d\\n\", p[3], q[3]);",
        "7 9\n",
        true,
    ),
    (
        "conditional",
        "const int *p = argc ? T(7).p() : nullptr; use(p); { T t(9); use(t.v); } \
         printf(\"%d\\n\", p[3]);",
        "7\n",
        true,
    ),
    (
        "extended",
        "const int *p; { const T &r = T(7); use(p = r.v); } { T t(9); use(t.v); } \
         printf(\"%d\\n\", p[3]);",
        "7\n",
        false,
    ),
    (
        "jump",
        "const int *p = nullptr; \
         for (int i = 0; i < 2; i++) { S s(i + 7); use(p = s.v); if (i) goto out; } \
         out: { T t(9); use(t.v); } printf(\"%d\\n\", p[3]);",
        "8\n",
        false,
    ),
    (
        "exception",
        "const int *p; try { S s(7); use(p = s.v); throw 1; } catch (int) {} \
         { T t(9); use(t.v); } printf(\"%d\\n\", p[3]);",
        "7\n",
        false,
    ),
    // The inlined function's variables are the caller's.
    ("inlined", "inlined(7, true); inlined(9, false); printf(\"%d\\n\", g[3]);", "7\n", false),
    (
        "inlined-temporary",
        "inlined_temporary(7, true); inlined_temporary(9, false); { T t(5); use(t.v); } \
         printf(\"%d\\n\", g[3]);",
        "7\n",
        true,
    ),
    (
        "inlined-after",
        "const int *p; { S s(7); use(p = s.v); } again(9); printf(\"%d\\n\", p[3]);",
        "7\n",
        false,
    ),
    // The read is an ordinary one, and no call may have changed the object.
    (
        "filled",
        "const int *p, *q; { filled(7, &p); } { filled(9, &q); } \
         printf(\"%d %d\\n\", p[3], q[3]);",
        "7 9\n",
        false,
    ),
    (
        "filled-loop",
        "const int *p = nullptr; int all = 0; \
         for (int i = 1; i < 4; i++) { if (p) all = all * 10 + p[3]; filled(i, &p); } \
         printf(\"%d %d\\n\", all, p[3]);",
        "12 3\n",
        false,
    ),
    (
        "filled-temporary",
        "const int *p, *q; filled_temporary(7, &p); filled_temporary(9, &q); \
         printf(\"%d %d\\n\", p[3], q[3]);",
        "7 9\n",
        true,
    ),
];

/// `-fstack-reuse=none` gives no object's storage to another one before the
/// end of the function, `named_vars` that of temporaries. Each program reads an object
/// after its lifetime, when another one of its size has been written.
#[test]
fn storage_after_a_lifetime() {
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-storage");
    for (name, body, printed, temporary) in STORAGE_PROGRAMS {
        let source = format!("{STORAGE} int main(int argc, char **) {{ {body} }}\n");
        fs::write(host.root.join(format!("{name}.cpp")), source).unwrap();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for optimize in ["-O0", "-O1", "-O2", "-O3"] {
                for option in ["-fstack-reuse=none", "-fstack-reuse=named_vars"] {
                    if option == "-fstack-reuse=named_vars" && !temporary {
                        continue;
                    }
                    let object = host.object(name, &[level, optimize, option]);
                    let what = format!("{name} {level} {optimize} {option}");
                    assert_eq!(host.link_and_run(&[object]), printed, "{what}");
                }
            }
        }
    }
}

/// LLVM's inliner ends the lifetime of an inlined function's objects, so
/// only the code generator keeps two of them apart.
#[test]
fn no_shared_places() {
    let host = host("gcc-options-places");
    let command = |words: &[&str]| {
        let (code, err) = run(&host.gxx, &[&[TARGET, "-###", "-O2", &*host.main], words].concat());
        assert_eq!(code, 0, "{words:?} {err}");
        err
    };
    for (option, wanted) in [
        ("-fstack-reuse=none", true),
        ("-fstack-reuse=named_vars", true),
        ("-fstack-reuse=all", false),
    ] {
        let object = command(&["-c", option]);
        assert_eq!(object.contains("\"-no-stack-coloring\""), wanted, "{object}");
        let link = command(&["-flto", option]);
        let word = "\"-Wl,-plugin-opt=-no-stack-coloring\"";
        assert_eq!(link.contains(word), wanted, "{link}");
        // A linker without the plugin does not know the word.
        let link = command(&["-fno-lto", option]);
        assert!(link.contains("\"-o\"") && !link.contains("-plugin-opt"), "{link}");
    }
}

/// How many objects have a lifetime with each value of `-fstack-reuse=`:
/// a temporary bound to a reference variable is one of the variables, and a
/// sanitizer that looks for uses after a scope keeps every marker.
#[test]
fn who_has_a_lifetime() {
    let host = host("gcc-options-lifetimes");
    let program = "struct T { int v[8]; T(int); }; void see(const T &); \
                   void f() { { const T &r = T(1); see(r); } { T t(2); see(t); } see(T(3)); }\n";
    fs::write(&host.main, program).unwrap();
    let count = |words: &[&str]| {
        let words = [&[TARGET, &*host.main], words].concat();
        ir(&host, &words).matches("call void @llvm.lifetime.start").count()
    };
    let reuse = ["-fstack-reuse=all", "-fstack-reuse=named_vars", "-fstack-reuse=none"];
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        // `T(1)`, `r`, `t` and `T(3)`.
        assert_eq!(reuse.map(|r| count(&[level, r])), [4, 3, 0], "{level}");
        for sanitizer in ["address", "memory", "hwaddress"] {
            let sanitize = format!("-fsanitize={sanitizer}");
            // They have markers at `-O0` too.
            for optimize in ["-O0", "-O2"] {
                let all = count(&[level, optimize, &sanitize, reuse[0]]);
                assert!(all >= 4, "{level} {optimize} {sanitize}: {all}");
                for r in &reuse[1..] {
                    assert_eq!(count(&[level, optimize, &sanitize, r]), all, "{sanitize} {r}");
                }
            }
        }
    }
}

/// What the three options decide in an IR text: whether a loop has
/// to make progress, whether a `delete` calls the `builtin` function, and
/// how many objects have a lifetime.
type Decided = (bool, bool, usize);

/// Reads them from `ir`.
fn decided(ir: &str) -> Decided {
    let builtin = |l: &str| l.starts_with("attributes #") && l.split(' ').any(|w| w == "builtin");
    (
        ir.contains("!\"llvm.loop.mustprogress\""),
        ir.lines().any(builtin),
        ir.matches("call void @llvm.lifetime.start").count(),
    )
}

const DECIDING: &str = r"
    struct D { int a[8]; D(int); ~D(); };
    void see(const D &);
    inline int all(unsigned n, D *d) {
        while (n > 1) n = n % 2 ? 3 * n + 1 : n / 2;
        { D v(1); see(v); }
        see(D(2));
        delete d;
        return n;
    }
";

/// A command's options, what [`decided`] says of [`DECIDING`] with them.
const DECISIONS: [(&[&str], Decided); 11] = [
    (&[], (true, true, 2)),
    (&["-ffinite-loops", "-flifetime-dse=2", "-fstack-reuse=all"], (true, true, 2)),
    (&["-fno-finite-loops"], (false, true, 2)),
    (&["-ffinite-loops", "-fno-finite-loops"], (false, true, 2)),
    (&["-fno-finite-loops", "-ffinite-loops"], (true, true, 2)),
    (&["-fno-lifetime-dse"], (true, false, 2)),
    (&["-flifetime-dse=0"], (true, false, 2)),
    (&["-flifetime-dse=1"], (true, true, 2)),
    (&["-fstack-reuse=named_vars"], (true, true, 1)),
    (&["-fstack-reuse=none"], (true, true, 0)),
    // The last one wins.
    (
        &["-fno-lifetime-dse", "-fstack-reuse=none", "-flifetime-dse", "-fstack-reuse=all"],
        (true, true, 2),
    ),
];

/// The IR kiln makes, before any pass of LLVM.
fn ir(host: &Host, words: &[&str]) -> String {
    let words = [
        &["-std=c++20", "-O2", "-Xclang", "-disable-llvm-passes", "-S", "-emit-llvm", "-o", "-"],
        words,
    ]
    .concat();
    let (code, out, err) = output(&host.gxx, &words);
    assert_eq!((code, &*err), (0, ""), "{words:?}");
    out
}

/// Nothing is recorded as ignored, and other programs do not know the
/// options but for clang's `-f[no-]finite-loops`.
#[test]
fn what_kiln_does() {
    let host = host("gcc-options-done");
    fs::write(&host.main, format!("{DECIDING} int use(D *d) {{ return all(9, d); }}\n")).unwrap();
    for target in [TARGET, "--target=aarch64-linux-gnu"] {
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for (words, wanted) in DECISIONS {
                let words = [&[target, level, &*host.main], words].concat();
                assert_eq!(decided(&ir(&host, &words)), wanted, "{words:?}");
                assert_eq!(host.ignored(&words[3..]), [""; 0]);
            }
        }
    }
    let args = |words: &[&str]| Args::parse_as(&host.gxx, &strings(words));
    let words = ["-fno-lifetime-dse", "-fno-finite-loops", "-fstack-reuse=none"];
    assert_eq!(args(&words).argv, words);
    for program in ["kiln++", "clang++"] {
        assert_eq!(host.check(program, &["-ffinite-loops", words[1]]), (0, String::new()));
        for option in ["-flifetime-dse", words[0], "-fstack-reuse=all", words[2]] {
            let error = format!("{program}: error: unknown argument: '{option}'\n");
            assert_eq!(host.check(program, &[option]), (1, error));
        }
    }
    for option in [words[0], words[2]] {
        let error = format!("g++: error: unknown argument: '{option}'\n");
        assert_eq!(host.check(&host.gxx, &["-Xclang", option]), (1, error));
    }
}

/// A module file is taken whatever the options of its producer and its
/// importer; what is imported is compiled with the importer's.
#[test]
fn an_importer_decides() {
    let host = host("gcc-options-module");
    let module = text(&host.root.join("m.cppm"));
    let bmi = text(&host.root.join("m.pcm"));
    let source = DECIDING.replace("struct D", "export struct D").replace("inline", "export inline");
    fs::write(&module, format!("export module m;\n{source}")).unwrap();
    fs::write(&host.main, "import m;\nint use(D *d) { return all(9, d); }\n").unwrap();
    let import = format!("-fmodule-file=m={bmi}");
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (producer, _) in DECISIONS {
            let words = [TARGET, level, "-std=c++20", "-O2", "--precompile", &module, "-o", &bmi];
            let words = [&words[..], producer].concat();
            assert_eq!(run(&host.gxx, &words), (0, String::new()));
            for (importer, wanted) in DECISIONS {
                if producer != importer && !producer.is_empty() && !importer.is_empty() {
                    continue;
                }
                let ir = ir(&host, &[&[TARGET, level, &*import, &*host.main], importer].concat());
                assert!(ir.contains("define linkonce_odr"), "{ir}");
                assert_eq!(decided(&ir), wanted, "{level} {producer:?} {importer:?}");
            }
        }
    }
}

/// A coroutine's variables and temporaries keep their storage too, across a
/// suspension and in its frame, and nothing is written to a frame that was
/// destroyed while the coroutine was being suspended.
#[test]
fn storage_in_a_coroutine() {
    const PROGRAM: &str = r#"
        using size_t = decltype(sizeof 0);
        extern "C" int printf(const char *, ...);
        extern "C" void *malloc(size_t);
        extern "C" void *memset(void *, int, size_t);
        namespace std {
        template <class R, class...> struct coroutine_traits { using promise_type = R::promise_type; };
        template <class P = void> struct coroutine_handle;
        template <> struct coroutine_handle<void> {
            void *p;
            static coroutine_handle from_address(void *p) noexcept { return {p}; }
            void *address() const noexcept { return p; }
            void resume() const { __builtin_coro_resume(p); }
            void destroy() const { __builtin_coro_destroy(p); }
        };
        template <class P> struct coroutine_handle {
            void *p;
            static coroutine_handle from_address(void *p) noexcept { return {p}; }
            static coroutine_handle from_promise(P &promise) {
                return {__builtin_coro_promise(&promise, alignof(P), true)};
            }
            void *address() const noexcept { return p; }
            operator coroutine_handle<>() const noexcept { return {p}; }
        };
        }
        using Handle = std::coroutine_handle<>;
        char *frame;
        size_t size;
        bool freed;
        struct Never {
            bool await_ready() noexcept { return true; }
            void await_suspend(Handle) noexcept {}
            void await_resume() noexcept {}
        };
        struct Task {
            struct promise_type {
                void *operator new(size_t n) { return frame = (char *)malloc(size = n); }
                // The storage stays, filled, so that a later write shows.
                void operator delete(void *p) { memset(p, 0xee, size); freed = true; }
                Task get_return_object() {
                    return {std::coroutine_handle<promise_type>::from_promise(*this)};
                }
                Never initial_suspend() noexcept { return {}; }
                Never final_suspend() noexcept { return {}; }
                void return_void() {}
                void unhandled_exception() {}
            };
            Handle handle;
        };
        struct T {
            int v[8];
            T(int x) { for (int &i : v) i = x; }
            const int *p() const { return v; }
        };
        __attribute__((noinline)) void use(const int *p) { asm volatile("" : : "r"(p) : "memory"); }
        // A coroutine that does nothing: its frame begins with these.
        void nothing(void *) {}
        struct { void (*resume)(void *), (*destroy)(void *); } noop = {nothing, nothing};
        // Suspends, or destroys the coroutine and leaves for another one.
        struct Leave {
            bool destroy;
            T copy = 1;
            bool await_ready() noexcept { return false; }
            __attribute__((noinline)) Handle await_suspend(Handle h) noexcept {
                if (destroy) h.destroy();
                return Handle::from_address(&noop);
            }
            int await_resume() noexcept { return copy.v[2]; }
        };
        Task run(bool destroy) {
            const int *p, *q = T(6).p();
            use(q);
            { T t(7); use(p = t.v); }
            int one = co_await Leave{destroy};
            { T t(9); use(t.v); }
            use(T(5).p());
            printf("%d %d %d\n", p[3], q[3], one);
        }
        int main() {
            Task a = run(false);
            a.handle.resume();
            printf("%d\n", freed);
            freed = false;
            run(true);
            int written = 0;
            for (size_t i = 0; i < size; i++) written += frame[i] != (char)0xee;
            printf("%d %d\n", freed, written);
        }
    "#;
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-coroutine");
    fs::write(host.root.join("co.cpp"), PROGRAM).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for optimize in ["-O0", "-O1", "-O2", "-O3"] {
            let words = [level, "-std=c++20", optimize, "-fstack-reuse=none"];
            let printed = host.link_and_run(&[host.object("co", &words)]);
            assert_eq!(printed, "7 6 1\n1\n1 0\n", "{words:?}");
        }
    }
}

/// The known limit of `-fno-aggressive-loop-optimizations`
/// (`docs/KNOWN_ISSUES.md` "Flags and attributes"), pinned as it is: g++
/// prints 7 with the option. The loop runs past the end of an array.
#[test]
fn a_loop_past_an_array_uses_its_bound() {
    const PROGRAM: &str = r#"
        extern "C" int printf(const char *, ...);
        int a[4];
        int pad[100];
        __attribute__((noinline)) int turns(int n) {
            int c = 0;
            for (int i = 0; i < n; i++) {
                a[i] = 1;
                c++;
                if (i >= 6) break;
            }
            return c;
        }
        int main() { printf("%d\n", turns(8)); }
    "#;
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-loop-limit");
    fs::write(host.root.join("loop.cpp"), PROGRAM).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for (optimize, printed) in [("-O0", "7\n"), ("-O2", "8\n")] {
            let words = [level, optimize, "-fno-aggressive-loop-optimizations"];
            assert_eq!(host.link_and_run(&[host.object("loop", &words)]), printed, "{words:?}");
        }
    }
}

/// `-fno-optimize-sibling-calls`: `dlsym(RTLD_NEXT, ...)` looks in the
/// libraries after the one that its return address is in. As a jump out of
/// `next_symbol` it would find the wrapper itself, 1.
#[test]
fn a_call_in_tail_position_returns_to_its_caller() {
    const WRAPPER: &str = r#"
        extern "C" void *dlsym(void *, const char *);
        extern "C" int version() { return 1; }
        extern "C" void *next_symbol(const char *name) { return dlsym((void *)-1l, name); }
    "#;
    const MAIN: &str = r#"
        extern "C" int printf(const char *, ...);
        extern "C" void *next_symbol(const char *);
        int main() {
            auto next = (int (*)())next_symbol("version");
            printf("%d\n", next ? next() : -1);
        }
    "#;
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-sibling");
    fs::write(host.root.join("real.cpp"), "extern \"C\" int version() { return 2; }\n").unwrap();
    fs::write(host.root.join("wrapper.cpp"), WRAPPER).unwrap();
    fs::write(host.root.join("start.cpp"), MAIN).unwrap();
    let library = |name: &str, words: &[&str]| {
        let object = host.object(name, &[words, &["-fPIC"]].concat());
        let library = text(&host.root.join(format!("lib{name}.so")));
        let mut link = std::process::Command::new(LINKER);
        assert!(link.args(["-shared", &object, "-o", &library]).status().unwrap().success());
        library
    };
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for optimize in ["-O0", "-O1", "-O2", "-O3"] {
            let words = [level, optimize, "-fno-optimize-sibling-calls"];
            let start = host.object("start", &[level, optimize]);
            // The last one is needed though nothing names a symbol of it.
            let objects = [
                start,
                "-Wl,--no-as-needed".to_owned(),
                library("wrapper", &words),
                library("real", &[level]),
            ];
            assert_eq!(host.link_and_run(&objects), "2\n", "{words:?}");
        }
        // The last one wins: a jump again.
        let words = [level, "-O2", "-fno-optimize-sibling-calls", "-foptimize-sibling-calls"];
        let objects = [
            host.object("start", &[level, "-O2"]),
            "-Wl,--no-as-needed".to_owned(),
            library("wrapper", &words),
            library("real", &[level]),
        ];
        assert_eq!(host.link_and_run(&objects), "1\n", "{words:?}");
    }
}

/// `-falign-functions=<n>` and its other spellings: the addresses of
/// functions of different sizes.
#[test]
fn addresses_of_functions() {
    const PROGRAM: &str = r#"
        extern "C" int printf(const char *, ...);
        volatile int v;
        __attribute__((noinline)) void one() { v = 1; }
        __attribute__((noinline)) void two() { v = 1; v = 2; }
        __attribute__((noinline)) static void three() { v = 1; v = 2; v = 3; v = 4; }
        struct S { __attribute__((noinline)) static void four() { v = v * 3; v = v / 7; } };
        int main() {
            one(), two(), three(), S::four();
            unsigned long all = 0;
            void (*functions[])() = {one, two, three, S::four};
            for (auto f : functions) all |= (unsigned long)f;
            printf("%lu\n", all % 256);
        }
    "#;
    if !have_linker() {
        return;
    }
    let host = host("gcc-options-align");
    fs::write(host.root.join("align.cpp"), PROGRAM).unwrap();
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for options in [
            &["-falign-functions=256"][..],
            &["-falign-functions=129"],
            &["-falign-functions=256:128", "-fno-align-functions"],
            &["-malign-functions=8"],
            &["-falign-functions=256", "-malign-functions=2"],
            &["-malign-functions=2", "-falign-functions=2", "-falign-functions=256:4:16"],
        ] {
            let words = [&[level, "-O2"], options].concat();
            assert_eq!(host.link_and_run(&[host.object("align", &words)]), "0\n", "{words:?}");
        }
    }
}

/// Two more of them stay in the command, and only GCC's own spellings need a
/// GCC driver.
#[test]
fn spellings_that_kiln_does() {
    let host = host("gcc-options-done");
    let every_program = ["-fno-optimize-sibling-calls", "-falign-functions=64"];
    let words = [&every_program[..], &["-falign-functions=64:32", "-malign-functions=6"]].concat();
    assert_eq!(host.ignored(&words), [""; 0]);
    assert_eq!(Args::parse_as(&host.gxx, &strings(&words)).argv, words);
    for program in ["kiln++", "clang++"] {
        assert_eq!(host.check(program, &every_program), (0, String::new()));
        for option in &words[2..] {
            let error = format!("{program}: error: unknown argument: '{option}'\n");
            assert_eq!(host.check(program, &[option]), (1, error));
        }
    }
    for program in [&*host.gxx, "clang++"] {
        for value in ["x", "", "65537", "-1"] {
            let (code, err) = host.check(program, &[&format!("-falign-functions={value}")]);
            let wanted =
                format!("error: invalid integral value '{value}' in '-falign-functions={value}'\n");
            assert!(code == 1 && err.ends_with(&wanted), "{err}");
        }
    }
}

/// The options that change the code.
const DONE: [&[&str]; 7] = [
    &[],
    &["-fno-optimize-sibling-calls"],
    &["-falign-functions=64"],
    &["-malign-functions=5"],
    &["-fno-finite-loops"],
    &["-fno-lifetime-dse"],
    &["-fstack-reuse=none"],
];

/// Two commands that differ in them share no snapshot of a precompiled
/// header and no context hash.
#[test]
fn a_build_depends_on_what_kiln_does() {
    let host = host("gcc-options-identity");
    let header = text(&host.root.join("h.h"));
    let pch = text(&host.root.join("h.pch"));
    fs::write(&header, "const int mark = 1;\n").unwrap();
    fs::write(&host.main, "static const int copy = mark;\n").unwrap();
    let note = |options: &[&str], more: &[&str]| {
        let words = [&[TARGET, "-fkiln-pch-snapshot", "-v"], options, more].concat();
        let (code, err) = run(&host.gxx, &words);
        assert_eq!(code, 0, "{err}");
        let mut notes = err.lines().filter_map(|l| Some(l.split_once("': snapshot ")?.1));
        notes.next().unwrap().to_owned()
    };
    let sets = DONE;
    let mut hashes = Vec::new();
    for writer in sets {
        assert_eq!(note(writer, &["-x", "c++-header", &header, "-o", &pch]), "written");
        for reader in sets {
            let note = note(reader, &["-include-pch", &pch, "-fsyntax-only", &host.main]);
            let used = note == "matches; restoring it";
            assert_eq!(used, writer == reader, "{writer:?} {reader:?}: {note}");
        }
        hashes.push(context_hash(&host, writer));
    }
    for (i, hash) in hashes.iter().enumerate() {
        assert!(!hashes[..i].contains(hash), "{:?}", sets[i]);
    }
}

/// Nor does a session go on with another value.
#[test]
fn a_session_compares_them() {
    let host = host("gcc-options-session");
    let options = || {
        let mut options = FrontEndOptions::default();
        options.decl_extents = true;
        options.record_lookups = true;
        options
    };
    let command =
        |words: &[&str]| strings(&[&[TARGET, "-fsyntax-only", &*host.main], words].concat());
    let sets = DONE;
    for one in sets {
        let parsed = run_front_end(&host.gxx, &command(one), options(), |fe| {
            let config = ExactPathConfig::from_front_end(fe);
            sets.map(|other| {
                let edit = ExactPathEdit::default();
                let words = command(other);
                let (ast, sm) = (fe.ast, fe.sm);
                let run =
                    run_exact_path(ast, sm, &config, &host.gxx, &words, options(), &edit, |_| ());
                match run {
                    Ok(_) => true,
                    Err(ExactPathError::ConfigMismatch { .. }) => false,
                    Err(other) => panic!("{other:?}"),
                }
            })
        });
        assert_eq!(parsed.unwrap().value, Some(sets.map(|other| other == one)), "{one:?}");
    }
}

/// A module file is taken with any value, and an inline function of the
/// module gets the importer's.
#[test]
fn an_importer_aligns_functions() {
    let host = host("gcc-options-module");
    let module = text(&host.root.join("m.cppm"));
    let bmi = text(&host.root.join("m.pcm"));
    let source = "export module m;\nexport inline int one(int x) { return x; }\n";
    fs::write(&module, source).unwrap();
    fs::write(&host.main, "import m;\nint use() { return one(9); }\n").unwrap();
    let import = format!("-fmodule-file=m={bmi}");
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        for producer in &DONE[..4] {
            let words = [TARGET, level, "-std=c++20", "--precompile", &module, "-o", &bmi];
            let words = [&words[..], producer].concat();
            assert_eq!(run(&host.gxx, &words), (0, String::new()));
            for (importer, wanted) in DONE.iter().zip([(0, ""), (2, ""), (0, "64"), (0, "32")]) {
                let words = [TARGET, level, "-std=c++20", &*import, &*host.main];
                let words = [&words[..], &["-S", "-emit-llvm", "-o", "-"]].concat();
                let (code, ir, err) = output(&host.gxx, &[&words[..], importer].concat());
                assert_eq!((code, &*err), (0, ""), "{producer:?} {importer:?}");
                let one = ir.lines().find(|l| l.starts_with("define linkonce_odr")).unwrap();
                let align = one.split_once(" align ").map_or("", |(_, rest)| &rest[..2]);
                let attributes = ir.matches("\"disable-tail-calls\"=\"true\"").count();
                assert_eq!((attributes.min(2), align), wanted, "{producer:?} {importer:?}\n{ir}");
            }
        }
    }
}

/// A `-MJ` fragment names kiln as its program, which does not know them. An
/// alignment of functions it does know, in clang's spelling.
#[test]
fn a_fragment_has_what_kiln_knows() {
    let host = host("gcc-options-mj");
    let fragment = |words: &[&str]| {
        let path = text(&host.root.join("fragment.json"));
        let (code, err) = host.check(&host.gxx, &[words, &["-MJ", &*path]].concat());
        assert_eq!(code, 0, "{err}");
        fs::read_to_string(path).unwrap()
    };
    let plain = fragment(&[]);
    assert!(plain.contains("-fsyntax-only"), "{plain}");
    let left_out = ["-fno-lifetime-dse", "-fstack-reuse=none", "--param", "inline-unit-growth=40"];
    assert_eq!(fragment(&left_out), plain);
    for (words, written) in [
        (&["-falign-functions=64"][..], &["-falign-functions=64"][..]),
        (&["-falign-functions=64:32"], &["-falign-functions=64"]),
        (&["-malign-functions=6"], &["-falign-functions=64"]),
        // The last one wins.
        (
            &["-falign-functions=16", "-falign-functions=64:32:8"],
            &["-falign-functions=16", "-falign-functions=64"],
        ),
        // `-falign-functions=` beats the other in either order.
        (&["-falign-functions=16", "-malign-functions=6"], &["-falign-functions=16"]),
        (&["-malign-functions=6", "-falign-functions=16:8"], &["-falign-functions=16"]),
    ] {
        assert_eq!(fragment(words), fragment(written), "{words:?}");
        for word in written {
            assert!(fragment(words).contains(&format!("\"{word}\"")), "{words:?}");
        }
        assert_ne!(fragment(words), plain);
    }
}

/// `scripts/gen-gcc-options.py --check` compares a table with compilers. Of
/// some of the table's compilers it says nothing that needs the listing of
/// the others. The compilers here are scripts.
#[test]
fn the_check_with_some_compilers() {
    let host = host("gcc-options-check");
    let python = |script_and_words: &[&str]| {
        std::process::Command::new("python3").args(script_and_words).output()
    };
    if python(&["--version"]).is_err() {
        eprintln!("skipping: no python3");
        return;
    }
    let script = concat!(env!("CARGO_MANIFEST_DIR"), "/../../scripts/gen-gcc-options.py");
    // It lists `optimizers` and `common`, and an option that matches `macros`
    // predefines another macro. 13 does not take `-fpicky`.
    let compiler = |major: &str, optimizers: &str, common: &str, macros: &str| {
        let list = |names: &str| {
            let lines = names.split_whitespace().map(|name| format!("  {name}   Do it.\\n"));
            format!("printf 'The following options are listed:\\n{}'", lines.collect::<String>())
        };
        let rejected = if major == "13" { "*never*|*picky*" } else { "*never*" };
        let program = format!(
            "#!/bin/sh\n\
             case \"$*\" in\n\
             --help=optimizers) {};;\n\
             --help=common) {};;\n\
             --help=*) ;;\n\
             {rejected}) exit 1;;\n\
             *-dM*) echo '#define A 1'; case \"$*\" in {macros}) echo '#define B 1';; esac;;\n\
             *) for i in 1 2 3 4 5 6; do\n\
             for j in 1 2 3 4 5 6; do echo \"probe.cpp: incomplete type $i\" >&2; done; done;;\n\
             esac\n",
            list(optimizers),
            list(common),
        );
        let path = host.root.join(format!("cxx-{major}"));
        install(&path, program.as_bytes());
        format!("x86:{major}={}", path.display())
    };
    let table = host.root.join("table.txt");
    let file = format!("--file={}", table.display());
    let check = |compilers: &[&str]| {
        let output = python(&[&[script, "--check", &file], compilers].concat()).unwrap();
        (output.status.code(), String::from_utf8(output.stdout).unwrap())
    };

    // 14 lists as an optimizer what 13 lists otherwise.
    let both = "-fboth -ffinite-loops -fstack-reuse=[all|none] -fpicky";
    let old = compiler("13", &format!("{both} -fgone -fnever"), "-fmoved", "none");
    let new = compiler("14", &format!("{both} -fmoved"), "-funknown", "none");
    let made = python(&[script, &file, &old, &new]).unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let text = fs::read_to_string(&table).unwrap();
    let rows: Vec<&str> = text.lines().filter(|line| !line.starts_with('#')).collect();
    let expected = [
        "ignored optimizer plain,no 13,14 - -fboth",
        "honoured optimizer plain,no 13,14 - -ffinite-loops",
        "ignored optimizer plain,no 13 - -fgone",
        "ignored optimizer plain,no 13,14 - -fmoved",
        "refused unmeasured - 13 - -fnever",
        "ignored optimizer plain,no 13,14 - -fpicky",
        "honoured optimizer value=all,value=none 13,14 - -fstack-reuse=",
        "refused other - 14 - -funknown",
    ];
    assert_eq!(rows, expected);
    assert_eq!(check(&[&old, &new]).0, Some(0));
    for (one, names) in [(&old, 7), (&new, 6)] {
        let clean = format!("{names} names of 1 compilers compared, 0 differences\n");
        assert_eq!(check(&[one]), (Some(0), clean));
    }

    // What the given compilers alone decide is still found.
    let changed = |optimizers: &str, common: &str, macros: &str| {
        let (code, text) = check(&[&compiler("13", optimizers, common, macros)]);
        (code, text.lines().next().unwrap().to_owned())
    };
    let all = format!("{both} -fgone -fnever");
    let found = |line: &str| (Some(1), line.to_owned());
    assert_eq!(
        changed(&all, "-fmoved", "*-fno-both*"),
        found("no longer safe to take: ignored optimizer plain,no 13,14 - -fboth: now macros")
    );
    assert_eq!(
        changed(&format!("{both} -fnever"), "-fmoved -fgone", "none"),
        found("no longer safe to take: ignored optimizer plain,no 13 - -fgone: now other")
    );
    assert_eq!(
        changed(&format!("{all} -fadded"), "-fmoved", "none"),
        found("not in the file: ignored optimizer plain,no 13 - -fadded")
    );
}

/// The name of a row, for a word as GCC's `--help=<class>` lists it: the
/// positive one, without its value.
fn listed_name(word: &str) -> String {
    let start = if word.starts_with("--param=") { "--param=".len() } else { 0 };
    let end = word[start..].find('=').map_or(word.len(), |at| start + at + 1);
    let name = word[..end].split(['<', '[']).next().unwrap();
    for (no, yes) in [("-fno-", "-f"), ("-mno-", "-m")] {
        if let Some(rest) = name.strip_prefix(no) {
            return format!("{yes}{rest}");
        }
    }
    name.to_owned()
}

/// The names of a `listing` that nobody classified.
fn unclassified(listing: &str) -> Vec<String> {
    let rows: HashMap<&str, &str> = TABLE
        .lines()
        .filter(|line| !line.starts_with('#'))
        .map(|line| (line.rsplit(' ').next().unwrap(), line))
        .collect();
    let options = listing.lines().filter_map(|line| line.strip_prefix("  -"));
    let names = options.map(|rest| {
        let words = format!("-{rest}");
        listed_name(words.split_whitespace().next().unwrap())
    });
    names.filter(|name| !rows.contains_key(&**name)).collect()
}

/// Every option a GCC lists has a row, whatever its verdict. The GCCs
/// asked are the ones installed and the one `KILN_GCC` names. For a new one
/// run `scripts/gen-gcc-options.py` (spec/driver.md).
#[test]
fn every_listed_option_is_classified() {
    let made_up = "  -flifetime-dse              \n  -fmade-up-option=<0,3>      Do it.\n";
    assert_eq!(unclassified(made_up), ["-fmade-up-option="]);

    let mut programs = vec!["g++-13".to_owned(), "g++-14".to_owned()];
    programs.extend(std::env::var("KILN_GCC").ok().filter(|gcc| !gcc.is_empty()));
    for program in programs {
        for class in ["optimizers", "params", "common", "target"] {
            let mut command = std::process::Command::new(&program);
            command.arg(format!("--help={class}"));
            command.env("LC_ALL", "C").env("COLUMNS", "200");
            let Ok(output) = command.output() else {
                eprintln!("skipping: no {program}");
                break;
            };
            let listing = String::from_utf8(output.stdout).unwrap();
            assert!(listing.lines().count() > 20, "{program} {class}: {listing}");
            assert_eq!(unclassified(&listing), [""; 0], "{program} --help={class}");
        }
    }
}
