//! What each output of the driver does with a path that is not a
//! regular file (WP-6019): a FIFO stays a FIFO and gets the output, a
//! symbolic link stays and the file it names gets it, a directory is an
//! error, for every kind of output. The `-o` of the hod route is in
//! `hod_backend.rs` and `backend_hook.rs`. Kinds that need LLVM's tools
//! are skipped without them.
#![forbid(unsafe_code)]
#![cfg(unix)]

mod output_target;
mod scratch;

use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::Path;
use std::process::{Command, Output, Stdio};

use output_target::{Fifo, is_link, output, read_only};

fn have(tool: &str) -> bool {
    Command::new(tool).arg("--version").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok()
}

struct Kind {
    name: &'static str,
    /// The command line; the output is `T`.
    args: &'static [&'static str],
    /// What the output starts with or holds.
    holds: &'static [u8],
    /// Written by `kiln_pp::bmi::write_file`: to a temporary file that is
    /// renamed over a regular file (spec/modules.md §11.3).
    renamed: bool,
    /// Runs LLVM's tools or clang's assembler.
    tools: bool,
}

const fn kind(name: &'static str, args: &'static [&'static str], holds: &'static [u8]) -> Kind {
    Kind { name, args, holds, renamed: false, tools: false }
}

const fn tool(name: &'static str, args: &'static [&'static str], holds: &'static [u8]) -> Kind {
    Kind { name, args, holds, renamed: false, tools: true }
}

const fn renamed(name: &'static str, args: &'static [&'static str], holds: &'static [u8]) -> Kind {
    Kind { name, args, holds, renamed: true, tools: false }
}

const KINDS: &[Kind] = &[
    tool("object", &["-c", "a.cpp", "-o", "T"], b"ELF"),
    tool("assembly", &["-S", "a.cpp", "-o", "T"], b".globl"),
    kind("IR", &["-S", "-emit-llvm", "a.cpp", "-o", "T"], b"define"),
    tool("bitcode", &["-c", "-emit-llvm", "a.cpp", "-o", "T"], b"BC"),
    tool("LTO object", &["-c", "-flto", "a.cpp", "-o", "T"], b"BC"),
    tool("assembled .s", &["-c", "s.s", "-o", "T"], b"ELF"),
    kind("-E", &["-E", "a.cpp", "-o", "T"], b"int f"),
    kind("-MD -MF", &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll", "-MD", "-MF", "T"], b"a.cpp"),
    kind("-M -MF", &["-M", "a.cpp", "-MF", "T"], b"a.cpp"),
    kind("-M -o", &["-M", "a.cpp", "-o", "T"], b"a.cpp"),
    kind("-MJ", &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll", "-MJ", "T"], b"\"file\""),
    kind(
        "-ftime-trace",
        &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll", "-ftime-trace=T"],
        b"traceEvents",
    ),
    kind(
        "constant evaluation report",
        &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll", "-fconstexpr-report=T"],
        b"",
    ),
    kind(
        "constant evaluation profile",
        &["-S", "-emit-llvm", "a.cpp", "-o", "a.ll", "-fconstexpr-profile=T"],
        b"",
    ),
    renamed("PCH", &["-x", "c++-header", "h.h", "-o", "T"], b""),
    renamed("module file", &["-std=c++20", "--precompile", "m.cppm", "-o", "T"], b"KILNBMI"),
    renamed(
        "-fmodule-output",
        &["-std=c++20", "-S", "-emit-llvm", "m.cppm", "-o", "m.ll", "-fmodule-output=T"],
        b"KILNBMI",
    ),
];

fn sources(d: &Path) {
    for (name, text) in [
        ("a.cpp", "int f(int x) { return x + 1; }\n"),
        ("h.h", "#pragma once\nint g();\n"),
        ("m.cppm", "export module m;\nexport int g() { return 1; }\n"),
        ("s.s", ".globl q\nq:\n .long 1\n"),
    ] {
        std::fs::write(d.join(name), text).unwrap();
    }
}

#[track_caller]
fn run(d: &Path, k: &Kind) -> Output {
    run_to(d, k, "T")
}

/// `cmd` in `d`, without the variables that would add outputs.
fn in_dir(mut cmd: Command, d: &Path) -> Command {
    cmd.current_dir(d).env_remove("KILN_BACKEND").env_remove("KILN_STATS_LOG");
    cmd
}

fn kilnpp() -> std::path::PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

/// [`run`] with the output `out` in place of `T`.
#[track_caller]
fn run_to(d: &Path, k: &Kind, out: &str) -> Output {
    let mut c = in_dir(Command::new(kilnpp()), d);
    let args = k.args.iter().map(|a| match a.strip_suffix('T') {
        Some(option) if option.is_empty() || option.ends_with('=') => format!("{option}{out}"),
        _ => (*a).to_owned(),
    });
    output(c.args(args))
}

#[track_caller]
fn compile(d: &Path, k: &Kind) {
    let o = run(d, k);
    assert!(o.status.success(), "{}: {}", k.name, String::from_utf8_lossy(&o.stderr));
}

#[track_caller]
fn check(k: &Kind, bytes: &[u8]) {
    let holds = k.holds.is_empty() || bytes.windows(k.holds.len()).any(|w| w == k.holds);
    assert!(!bytes.is_empty() && holds, "{}: {} bytes", k.name, bytes.len());
}

fn tools() -> bool {
    let tools = have("llc-19") && have("opt-19") && have("clang++-19");
    if !tools {
        eprintln!("skipping the outputs of LLVM's tools: llc-19 / opt-19 / clang++-19 not found");
    }
    tools
}

fn kinds() -> impl Iterator<Item = &'static Kind> {
    let tools = tools();
    KINDS.iter().filter(move |k| tools || !k.tools)
}

#[test]
fn a_fifo_gets_the_output_and_stays() {
    for k in kinds() {
        let d = scratch::scratch("out-fifo");
        sources(&d);
        let fifo = Fifo::new(&d.join("T"));
        compile(&d, k);
        check(k, &fifo.finish());
    }
}

/// A link to a file, then a link to nothing. clang 22 writes a module
/// file through a link too, and replaces the link of a PCH and of most
/// other outputs (spec/pch.md "Deviations from clang").
#[test]
fn a_symlink_stays_and_its_file_gets_the_output() {
    for k in kinds() {
        for old in [Some("OLD"), None] {
            let d = scratch::scratch("out-link");
            sources(&d);
            if let Some(old) = old {
                std::fs::write(d.join("real"), old).unwrap();
            }
            symlink("real", d.join("T")).unwrap();
            compile(&d, k);
            assert!(is_link(&d.join("T")), "{}, from {old:?}", k.name);
            check(k, &std::fs::read(d.join("real")).unwrap());
        }
    }
}

fn renamed_kinds() -> impl Iterator<Item = &'static Kind> {
    KINDS.iter().filter(|k| k.renamed)
}

/// The names in `d` that a temporary file of an output has.
fn temporaries(d: &Path) -> Vec<String> {
    let names = std::fs::read_dir(d).unwrap().map(|e| e.unwrap().file_name());
    names.map(|n| n.to_string_lossy().into_owned()).filter(|n| n.contains(".tmp.")).collect()
}

/// A link to a link to a file, each relative to its own directory; the
/// file is still replaced as a whole (its other name keeps the old one).
#[test]
fn a_chain_of_links_is_resolved_from_each_link() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-chain");
        sources(&d);
        std::fs::create_dir(d.join("sub")).unwrap();
        std::fs::create_dir(d.join("deep")).unwrap();
        std::fs::write(d.join("deep/real"), "OLD").unwrap();
        std::fs::hard_link(d.join("deep/real"), d.join("other")).unwrap();
        symlink("sub/next", d.join("T")).unwrap();
        symlink("../deep/real", d.join("sub/next")).unwrap();
        compile(&d, k);
        assert!(is_link(&d.join("T")) && is_link(&d.join("sub/next")), "{}", k.name);
        check(k, &std::fs::read(d.join("deep/real")).unwrap());
        assert_eq!(std::fs::read(d.join("other")).unwrap(), b"OLD", "{}", k.name);
        for dir in [".", "sub", "deep"] {
            assert_eq!(temporaries(&d.join(dir)), [""; 0], "{}: {dir}", k.name);
        }
    }
}

/// Links that name each other, and a link that names itself: an error, as
/// clang's.
#[test]
fn a_loop_of_links_is_an_error() {
    for k in renamed_kinds() {
        for next in ["next", "T"] {
            let d = scratch::scratch("out-loop");
            sources(&d);
            symlink(next, d.join("T")).unwrap();
            if next != "T" {
                symlink("T", d.join(next)).unwrap();
            }
            let o = run(&d, k);
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(o.status.code(), Some(1), "{}: {err}", k.name);
            assert!(err.contains("unable to open output file 'T'"), "{}: {err}", k.name);
            assert!(is_link(&d.join("T")) && is_link(&d.join(next)), "{}", k.name);
            assert_eq!(temporaries(&d), [""; 0], "{}", k.name);
        }
    }
}

/// A link to a FIFO: both stay, the FIFO gets the output. A link to a
/// directory: an error, both stay.
#[test]
fn a_link_to_a_fifo_or_a_directory_stays() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-link-special");
        sources(&d);
        symlink("special", d.join("T")).unwrap();
        let fifo = Fifo::new(&d.join("special"));
        compile(&d, k);
        check(k, &fifo.finish());
        assert!(is_link(&d.join("T")), "{}", k.name);
        std::fs::remove_file(d.join("special")).unwrap();
        std::fs::create_dir(d.join("special")).unwrap();
        assert!(!run(&d, k).status.success(), "{}", k.name);
        assert!(is_link(&d.join("T")) && d.join("special").is_dir(), "{}", k.name);
        assert_eq!(std::fs::read_dir(d.join("special")).unwrap().count(), 0, "{}", k.name);
    }
}

/// No temporary file can be made beside the link's file: it is written in
/// place. First because the temporary file's name would be too long, for
/// any user; then in a read-only directory, which does not stop root (the
/// file is then replaced as usual: that half shows nothing as root).
#[test]
fn a_linked_file_is_written_in_place_without_a_temporary() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-in-place");
        sources(&d);
        let long = "n".repeat(255);
        // Longer than any output: what is written in place is cut too.
        let old = "OLD ".repeat(100_000);
        std::fs::write(d.join(&long), &old).unwrap();
        std::fs::hard_link(d.join(&long), d.join("other")).unwrap();
        symlink(&long, d.join("T")).unwrap();
        compile(&d, k);
        assert!(is_link(&d.join("T")), "{}", k.name);
        let now = std::fs::read(d.join(&long)).unwrap();
        check(k, &now);
        assert!(!now.ends_with(b"OLD "), "{}: the old file's end is still there", k.name);
        assert!(std::fs::read(d.join("other")).unwrap() == now, "{}: the other name", k.name);

        let dir = d.join("read-only");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("real"), &old).unwrap();
        std::fs::remove_file(d.join("T")).unwrap();
        symlink("read-only/real", d.join("T")).unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let o = run(&d, k);
        mode(0o755);
        assert!(o.status.success(), "{}: {}", k.name, String::from_utf8_lossy(&o.stderr));
        assert!(is_link(&d.join("T")), "{}", k.name);
        let now = std::fs::read(dir.join("real")).unwrap();
        check(k, &now);
        assert!(!now.ends_with(b"OLD "), "{}: the old file's end is still there", k.name);
    }
}

/// Without a link the output is never written in place: where no temporary
/// file can be made beside it, here because its name would be too long,
/// that is an error and the earlier file stays whole.
#[test]
fn a_file_without_a_link_is_never_written_in_place() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-direct");
        sources(&d);
        let long = "n".repeat(255);
        std::fs::write(d.join(&long), "OLD").unwrap();
        let o = run_to(&d, k, &long);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{}: {err}", k.name);
        assert!(err.contains("unable to open output file"), "{}: {err}", k.name);
        assert_eq!(std::fs::read(d.join(&long)).unwrap(), b"OLD", "{}", k.name);
    }
}

/// A link to a file that may not be written: an error, as clang's, and
/// both stay, although the directory would allow the rename. Skipped as
/// root, who may write any file: this runs only as an ordinary user.
#[test]
fn a_link_to_a_read_only_file_is_an_error() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-read-only-file");
        sources(&d);
        if !read_only(&d.join("real")) {
            return;
        }
        symlink("real", d.join("T")).unwrap();
        let o = run(&d, k);
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{}: {err}", k.name);
        assert!(err.contains("unable to open output file 'T'"), "{}: {err}", k.name);
        assert!(is_link(&d.join("T")), "{}", k.name);
        assert_eq!(std::fs::read(d.join("real")).unwrap(), b"OLD", "{}", k.name);
        assert_eq!(temporaries(&d), [""; 0], "{}", k.name);
    }
}

/// The link's file is on another file system, where a rename from the
/// link's directory would fail.
#[test]
fn a_link_to_another_file_system() {
    use std::os::unix::fs::MetadataExt as _;
    for k in renamed_kinds() {
        let d = scratch::scratch("out-far");
        sources(&d);
        let far = scratch::scratch_in(&std::env::temp_dir(), "wp6019-far");
        let dev = |p: &Path| std::fs::metadata(p).unwrap().dev();
        if dev(&d) == dev(&far) {
            eprintln!("skipping: the temporary directory is on the same file system");
            return;
        }
        std::fs::write(far.join("real"), "OLD").unwrap();
        symlink(far.join("real"), d.join("T")).unwrap();
        compile(&d, k);
        assert!(is_link(&d.join("T")), "{}", k.name);
        check(k, &std::fs::read(far.join("real")).unwrap());
        assert_eq!(temporaries(&far), [""; 0], "{}", k.name);
    }
}

/// A directory is an error and stays (`-ftime-trace=<dir>` names the
/// directory of the trace; the assembler is clang's, which removes an
/// empty one as clang does).
#[test]
fn a_directory_is_an_error_and_stays() {
    for k in kinds().filter(|k| !matches!(k.name, "-ftime-trace" | "assembled .s")) {
        let d = scratch::scratch("out-dir");
        sources(&d);
        std::fs::create_dir(d.join("T")).unwrap();
        assert!(!run(&d, k).status.success(), "{}", k.name);
        assert!(std::fs::symlink_metadata(d.join("T")).unwrap().is_dir(), "{}", k.name);
    }
}

/// Every file under `d` with its content, links as such.
fn tree(d: &Path) -> Vec<(String, Vec<u8>)> {
    let mut all = Vec::new();
    for e in std::fs::read_dir(d).unwrap() {
        let path = e.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if is_link(&path) {
            let to = std::fs::read_link(&path).unwrap();
            all.push((name, format!("-> {}", to.display()).into_bytes()));
        } else if path.is_dir() {
            all.extend(tree(&path).into_iter().map(|(n, b)| (format!("{name}/{n}"), b)));
        } else {
            all.push((name, std::fs::read(&path).unwrap()));
        }
    }
    all.sort();
    all
}

/// Every file of `before` is still in `d`, unchanged; new ones may be
/// there.
#[track_caller]
fn kept(d: &Path, before: &[(String, Vec<u8>)], what: &str) {
    let now = tree(d);
    for old in before {
        assert!(now.contains(old), "{what}: {} changed", old.0);
    }
}

/// `run` is refused because `out` is the input file `input`, and no file
/// that was in `d` has changed; another output of the run may be new.
#[track_caller]
fn refused(d: &Path, what: &str, out: &str, input: &str, run: impl FnOnce() -> Output) {
    let before = tree(d);
    let o = run();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{what}: {err}");
    let want = format!("unable to open output file '{out}': 'it is the input file {input}'");
    assert!(err.contains(&want), "{what}: {err}");
    kept(d, &before, what);
}

/// Each kind of output given the job's own input: by its name, through a
/// link, through a link to a link, and as the file's other name.
#[test]
fn an_output_that_is_the_input_is_an_error() {
    for k in kinds() {
        let d = scratch::scratch("out-is-input");
        sources(&d);
        let input = *k.args.iter().find(|a| d.join(a).is_file()).unwrap();
        refused(&d, k.name, input, input, || run_to(&d, k, input));
        symlink(input, d.join("T")).unwrap();
        refused(&d, k.name, "T", input, || run(&d, k));
        symlink("T", d.join("T2")).unwrap();
        refused(&d, k.name, "T2", input, || run_to(&d, k, "T2"));
        std::fs::hard_link(d.join(input), d.join("other")).unwrap();
        refused(&d, k.name, "other", input, || run_to(&d, k, "other"));
    }
}

/// The other ways to name an input as an output: a second input, the
/// output of a link, a default name, a header found in the include path.
#[test]
fn every_way_to_name_an_input_as_an_output_is_an_error() {
    const CXX: &str = "int f(int x) { return x + 1; }\n";
    // (the file, the output, the input as reported, the command line)
    #[rustfmt::skip]
    let forms: &[(&str, &str, &str, &[&str])] = &[
        ("a.cpp", "a.cpp", "a.cpp", &["-fsyntax-only", "-fdump-ast", "a.cpp", "-o", "a.cpp"]),
        ("p.S", "p.S", "p.S", &["-fsyntax-only", "p.S", "-o", "p.S"]),
        ("a.cpp", "./a.cpp", "a.cpp", &["-c", "a.cpp", "-o", "./a.cpp"]),
        ("b.cpp", "b.cpp", "b.cpp", &["-c", "a.cpp", "b.cpp", "-MJ", "b.cpp"]),
        ("b.cpp", "b.cpp", "b.cpp", &["-c", "a.cpp", "b.cpp", "-MD", "-MF", "b.cpp"]),
        ("b.cpp", "b.cpp", "b.cpp", &["-E", "a.cpp", "b.cpp", "-o", "b.cpp"]),
        ("p.S", "p.S", "p.S", &["-S", "p.S", "-o", "p.S"]),
        ("b.o", "b.o", "b.o", &["a.cpp", "b.o", "-o", "b.o"]),
        ("b.o", "b.o", "b.o", &["-c", "a.cpp", "b.o", "-o", "b.o"]),
        ("b.o", "b.o", "b.o", &["b.o", "-o", "b.o"]),
        ("a.out", "a.out", "a.out", &["-x", "c++", "a.out"]),
        ("d.o", "d.o", "d.o", &["-c", "-x", "c++", "d.o"]),
        ("d.s", "d.s", "d.s", &["-S", "-x", "c++", "d.s"]),
        ("d.ll", "d.ll", "d.ll", &["-S", "-emit-llvm", "-x", "c++", "d.ll"]),
        ("d.d", "d.d", "d.d", &["-c", "-MD", "-x", "c++", "d.d"]),
        ("d.dwo", "d.dwo", "d.dwo", &["-c", "-g", "-gsplit-dwarf", "-x", "c++", "d.dwo"]),
        ("d.json", "d.json", "d.json", &["-c", "-ftime-trace", "-x", "c++", "d.json"]),
        ("d.gcno", "/d.gcno", "d.gcno", &["-c", "--coverage", "-x", "c++", "d.gcno"]),
        ("h.h", "h.h", "h.h", &["-std=c++20", "-x", "c++-header-unit-header", "h.h", "-o", "h.h"]),
        ("h.h", "h.h", "h.h", &["-std=c++20", "-fmodule-header", "h.h", "-o", "h.h"]),
        ("inc/i.h", "inc/i.h", "inc/i.h", &["-std=c++20", "-Iinc", "-x", "c++-user-header", "i.h", "-o", "inc/i.h"]),
        ("inc/i.h", "inc/i.h", "inc/i.h", &["-std=c++20", "-Iinc", "-x", "c++-system-header", "i.h", "-o", "inc/i.h"]),
        ("inc/i.h", "inc/i.h", "inc/i.h", &["-std=c++20", "-Iinc", "-fmodule-header=user", "i.h", "-o", "inc/i.h"]),
    ];
    for (file, out, input, args) in forms {
        let d = scratch::scratch("out-input-forms");
        sources(&d);
        std::fs::create_dir(d.join("inc")).unwrap();
        // A header unit defines no function that is not inline.
        let text = if file.contains(".h") { "int f(int x);\n" } else { CXX };
        std::fs::write(d.join(file), text).unwrap();
        // The notes file is absolute.
        let abs = d.join(file).display().to_string();
        let out = if out.starts_with('/') { &abs } else { *out };
        refused(&d, &args.join(" "), out, input, || {
            output(in_dir(Command::new(kilnpp()), &d).args(*args))
        });
    }
}

/// A looked-up header behind a link, and an input under
/// `-working-directory`.
#[test]
fn an_input_is_found_where_the_job_finds_it() {
    let d = scratch::scratch("out-input-lookup");
    sources(&d);
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::write(d.join("inc/i.h"), "int g();\n").unwrap();
    symlink("inc/i.h", d.join("T")).unwrap();
    let kiln = |args: &[&str]| output(in_dir(Command::new(kilnpp()), &d).args(args));
    let args = ["-std=c++20", "-Iinc", "-x", "c++-user-header", "i.h", "-o", "T"];
    refused(&d, "user header", "T", "inc/i.h", || kiln(&args));
    std::fs::write(d.join("inc/a.cpp"), "int f();\n").unwrap();
    let args = ["-working-directory", "inc", "-c", "a.cpp", "-o", "../inc/a.cpp"];
    refused(&d, "-working-directory", "../inc/a.cpp", "a.cpp", || kiln(&args));
}

/// What stays as it was: a run that writes no file where the input is, an
/// input that does not exist, and a device as input.
#[test]
fn an_input_that_no_job_writes_to_is_no_error() {
    let d = scratch::scratch("out-input-none");
    sources(&d);
    let kiln = |args: &[&str]| output(in_dir(Command::new(kilnpp()), &d).args(args));
    let text = |o: &Output| String::from_utf8_lossy(&o.stderr).into_owned();
    std::fs::write(d.join("s.o"), "unused").unwrap();
    assert!(kiln(&["-std=c++20", "--precompile", "m.cppm"]).status.success());
    let pcm = std::fs::read(d.join("m.pcm")).unwrap();
    for args in [
        &["-S", "-emit-llvm", "m.pcm", "-fmodule-output", "-std=c++20"][..],
        &["-S", "-emit-llvm", "m.pcm", "-fmodule-output=m.pcm", "-std=c++20"],
        &["-S", "s.s"],
        &["-S", "s.s", "-o", "s.s"],
        &["-c", "s.o", "-o", "s.o"],
        &["-S", "-emit-llvm", "a.cpp", "-MF", "a.cpp"],
        &["-S", "-emit-llvm", "-x", "c++", "/dev/null", "-o", "null.ll"],
        // The output is there from the run before.
        &["-S", "-emit-llvm", "-x", "c++", "/dev/null", "-o", "null.ll"],
        &["-E", "a.cpp", "-o", "-"],
    ] {
        let o = kiln(args);
        assert!(o.status.success(), "{args:?}: {}", text(&o));
    }
    assert!(std::fs::read(d.join("m.pcm")).unwrap() == pcm);
    assert_eq!(std::fs::read(d.join("s.o")).unwrap(), b"unused");
    let before = tree(&d);
    let o = kiln(&["-c", "none.cpp", "-o", "a.cpp"]);
    assert!(text(&o).contains("no such file or directory: 'none.cpp'"), "{}", text(&o));
    assert!(!text(&o).contains("unable to open output file"), "{}", text(&o));
    assert!(tree(&d) == before);
}

/// The write itself fails (here at the file-size limit), without a link
/// and in both cases that write in place: a file the run made is removed,
/// one that was there is emptied (its old content is gone by then), and
/// the link stays. Where a temporary file can be made (without a link, and
/// as root in the read-only directory) the old file stays whole.
#[test]
fn a_failed_write_leaves_no_part_of_a_file() {
    for k in renamed_kinds() {
        let d = scratch::scratch("out-limit");
        sources(&d);
        let limited = |out: &str| {
            let mut c = in_dir(Command::new("sh"), &d);
            c.args(["-c", "trap '' XFSZ; ulimit -f 1; exec \"$@\"", "sh"]).arg(kilnpp());
            c.args(k.args.iter().map(|a| match a.strip_suffix('T') {
                Some(option) if option.is_empty() || option.ends_with('=') => {
                    format!("{option}{out}")
                }
                _ => (*a).to_owned(),
            }));
            let o = output(&mut c);
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(o.status.code(), Some(1), "{}: {err}", k.name);
            assert!(err.contains(&format!("unable to open output file '{out}'")), "{err}");
        };
        std::fs::write(d.join("direct"), "OLD").unwrap();
        limited("direct");
        assert_eq!(std::fs::read(d.join("direct")).unwrap(), b"OLD", "{}", k.name);

        symlink("new", d.join("T")).unwrap();
        limited("T");
        assert!(is_link(&d.join("T")), "{}", k.name);
        assert!(!d.join("new").exists(), "{}: a part of the file is left", k.name);

        // Through two links: the file goes, not the second link.
        symlink("second", d.join("C")).unwrap();
        symlink("new", d.join("second")).unwrap();
        limited("C");
        assert!(is_link(&d.join("C")) && is_link(&d.join("second")), "{}", k.name);
        assert!(!d.join("new").exists(), "{}: a part of the file is left", k.name);

        let long = "n".repeat(255);
        std::fs::write(d.join(&long), "OLD").unwrap();
        symlink(&long, d.join("L")).unwrap();
        limited("L");
        assert!(is_link(&d.join("L")), "{}", k.name);
        assert_eq!(std::fs::read(d.join(&long)).unwrap(), b"", "{}", k.name);
        std::fs::write(d.join(&long), "OLD").unwrap();
        symlink("L", d.join("L2")).unwrap();
        limited("L2");
        assert!(is_link(&d.join("L")) && is_link(&d.join("L2")), "{}", k.name);
        assert_eq!(std::fs::read(d.join(&long)).unwrap(), b"", "{}", k.name);

        let dir = d.join("read-only");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("real"), "OLD").unwrap();
        symlink("read-only/real", d.join("R")).unwrap();
        let mode = |m| std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(m)).unwrap();
        mode(0o555);
        let root = std::fs::write(dir.join("probe"), "").is_ok();
        limited("R");
        mode(0o755);
        assert!(is_link(&d.join("R")), "{}", k.name);
        let old: &[u8] = if root { b"OLD" } else { b"" };
        assert_eq!(std::fs::read(dir.join("real")).unwrap(), old, "{}", k.name);
        for at in [&d, &dir] {
            assert_eq!(temporaries(at), [""; 0], "{}", k.name);
        }
    }
}

/// `-fsyntax-only` without a dump writes nothing to `-o`, as clang: no new
/// file, a file or the source itself there stays, with one input and with
/// two. A dump, and the text of a `.S`, go to it.
#[test]
fn a_syntax_check_does_not_touch_the_output_path() {
    let d = scratch::scratch("out-syntax");
    sources(&d);
    std::fs::write(d.join("b.cpp"), "int h();\n").unwrap();
    std::fs::write(d.join("p.S"), "#define X 1\n.long X\n").unwrap();
    std::fs::write(d.join("old"), "OLD").unwrap();
    symlink("a.cpp", d.join("T")).unwrap();
    symlink("none", d.join("dangling")).unwrap();
    let kiln = |args: &[&str]| {
        let o = output(in_dir(Command::new(kilnpp()), &d).arg("-fsyntax-only").args(args));
        assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
        assert!(o.stdout.is_empty(), "{args:?}");
    };
    let before = tree(&d);
    for out in ["new", "old", "a.cpp", "T", "dangling", "no-dir/new"] {
        kiln(&["a.cpp", "-o", out]);
        kiln(&["a.cpp", "b.cpp", "-o", out]);
        assert!(tree(&d) == before, "-o {out}");
    }
    kiln(&["a.cpp", "-fdump-ast", "-o", "old"]);
    let dump = std::fs::read_to_string(d.join("old")).unwrap();
    assert!(dump.contains("FunctionDecl"), "{dump}");
    kiln(&["p.S", "-o", "new"]);
    assert!(std::fs::read_to_string(d.join("new")).unwrap().contains(".long 1"));
}

/// The files of the tests below: [`sources`], a module with its unit, the
/// object of an empty `main`, and `links` (name, the file it names).
fn linked(what: &str, links: &[(&str, &str)]) -> scratch::ScratchDir {
    let d = scratch::scratch(what);
    sources(&d);
    for (name, text) in [
        ("b.cpp", "int main() { return 0; }\n"),
        ("m.cpp", "module m;\nint impl() { return g(); }\nint main() { return impl() - 1; }\n"),
        ("p.S", "#define X 1\n.long X\n"),
        ("q.o", ".long 1\n"),
        ("d.gcno", "int f(int x) { return x + 1; }\n"),
    ] {
        std::fs::write(d.join(name), text).unwrap();
    }
    for dir in ["quote", "angle"] {
        std::fs::create_dir(d.join(dir)).unwrap();
        std::fs::write(d.join(dir).join("i.h"), format!("int {dir}();\n")).unwrap();
    }
    for (name, to) in links {
        symlink(to, d.join(name)).unwrap();
    }
    d
}

/// A link and the file it names.
type Link = (&'static str, &'static str);
/// Whether the command runs LLVM's tools, the links, the command.
type Unwritten = (bool, &'static [Link], &'static str);
/// Whether the command runs LLVM's tools, the links, the output and the
/// input as reported, the command, the new files.
type Written =
    (bool, &'static [Link], &'static str, &'static str, &'static str, &'static [&'static str]);

/// The names between spaces.
fn words(line: &str) -> Vec<&str> {
    line.split_whitespace().collect()
}

/// An input at a name the command does not write is no error, whatever
/// other command would write it: the input stays, the exit status is 0
/// (WP-6287: each of these was refused, or a list of the outputs made
/// beforehand could refuse it).
#[test]
fn an_input_at_a_name_nothing_writes_is_no_error() {
    #[rustfmt::skip]
    let forms: &[Unwritten] = &[
        // No module file for a unit that is no interface.
        (true, &[], "-std=c++20 -fmodule-output -fmodule-file=m=m.pcm m.cpp m.pcm -o app"),
        (true, &[], "-std=c++20 -c -fmodule-output -fmodule-file=m=m.pcm m.cpp m.pcm"),
        (true, &[], "-std=c++20 -fmodule-output=m.pcm -fmodule-file=m=m.pcm m.cpp m.pcm -o app"),
        (true, &[("a.pcm", "a.cpp")], "-std=c++20 -c -fmodule-output a.cpp"),
        // The object of an assembly input, not the bitcode or module name.
        (true, &[("p.bc", "p.S")], "-c -emit-llvm p.S"),
        (true, &[("p.pcm", "p.S")], "-std=c++20 --precompile p.S"),
        // No dependency file, trace or split debug information.
        (true, &[("s.d", "s.s")], "-c -MD s.s"),
        (true, &[("s.json", "s.s"), ("s.dwo", "s.s")], "-c -g -gsplit-dwarf -ftime-trace s.s"),
        (true, &[("a.dwo", "a.cpp")], "-S -g -gsplit-dwarf a.cpp"),
        (true, &[("a.gcno", "a.cpp")], "-c a.cpp"),
        (true, &[("a.gcno", "a.cpp")], "-c --coverage -Xclang -disable-llvm-passes a.cpp"),
        (true, &[("a.gcno", "a.cpp")], "-c -fprofile-arcs a.cpp"),
        (true, &[("a.gcno", "a.cpp")], "-c --coverage -fprofile-arcs -fno-test-coverage a.cpp -o x.o"),
        // A link's object is a temporary; only a link writes a.out.
        (true, &[("b.o", "b.cpp")], "b.cpp -o app"),
        // `-o` as a name: another file's, and an option of the linker.
        (true, &[("-o", "a.cpp")], "-c a.cpp -o x.o"),
        (true, &[("x", "b.cpp")], "b.cpp -Wl,-soname,x -o app"),
        (false, &[("a.out", "h.h")], "h.h"),
        (true, &[("a.out", "a.cpp")], "-c a.cpp"),
        // A header unit is made only by a compile.
        (false, &[("h.pcm", "h.h")], "-std=c++20 -E -x c++-header-unit-header h.h"),
        // Named after `-o`, not after the input; `-MF` before `-o`.
        (false, &[("a.json", "a.cpp")], "-E -ftime-trace a.cpp -o x.i"),
        (false, &[("y", "a.cpp")], "-M -MF x.d a.cpp -o y"),
        // Standard output.
        (false, &[("-", "a.cpp")], "-E a.cpp -o -"),
        (false, &[("-", "a.cpp")], "-M a.cpp -MF -"),
        (true, &[("-", "a.cpp")], "-c a.cpp -o -"),
        (false, &[], "-fsyntax-only s.s -o s.s"),
        (false, &[], "-fsyntax-only a.cpp s.s -o s.s"),
        // The other header of the name.
        (false, &[], "-std=c++20 -iquote quote -Iangle -x c++-user-header i.h -o angle/i.h"),
        (false, &[], "-std=c++20 -iquote quote -Iangle -x c++-system-header i.h -o quote/i.h"),
        // kiln's own switch for its tests writes nothing without the keys,
        // or without the marks.
        (false, &[("T", "a.cpp")], "-S -emit-llvm -fkiln-discard-trials-log=T a.cpp"),
        (false, &[("T", "a.cpp")], "-fsyntax-only -fkiln-discard-trials-log=T a.cpp"),
        (false, &[("T", "a.cpp")], "-fsyntax-only -fkiln-written-ref-keys -fkiln-discard-trials-log=T -fkiln-discard-marks=on a.cpp"),
        // Nothing runs.
        (true, &[], "-### -c a.cpp -o a.cpp"),
    ];
    let tools = tools();
    for (tool, links, line) in forms.iter().filter(|(t, ..)| tools || !t) {
        let d = linked("out-not-written", links);
        let kiln = |line: &str| {
            let o = output(in_dir(Command::new(kilnpp()), &d).args(words(line)));
            let err = String::from_utf8_lossy(&o.stderr).into_owned();
            assert!(o.status.success(), "{line} (tools: {tool}): {err}");
            assert!(!err.contains("it is the input file"), "{line}: {err}");
        };
        kiln("-std=c++20 --precompile m.cppm -o m.pcm");
        let mut before = tree(&d);
        // The one output named is the header that is no input.
        before
            .retain(|(name, _)| !line.ends_with(&format!("-o {name}")) || !name.ends_with("/i.h"));
        kiln(line);
        kept(&d, &before, line);
    }
}

/// An input at the name the job really writes is refused, also where that
/// is not the usual name of such an output; every other output of the
/// command is whole.
#[test]
fn an_input_at_the_name_a_job_writes_is_an_error() {
    #[rustfmt::skip]
    let forms: &[Written] = &[
        // The object of an assembly input under -emit-llvm.
        (true, &[], "q.o", "q.o", "-c -emit-llvm -x assembler q.o", &[]),
        (true, &[], "q.o", "q.o", "-c -emit-llvm -x assembler-with-cpp q.o", &[]),
        (true, &[("p.o", "p.S")], "p.o", "p.S", "-c -emit-llvm p.S", &[]),
        (true, &[("p.o", "p.S")], "p.o", "p.S", "-c -flto p.S", &[]),
        (true, &[("s.o", "s.s")], "s.o", "s.s", "-c a.cpp s.s", &["a.o"]),
        // Preprocessed text goes to standard output, and its trace to `-.json`.
        (false, &[("-.json", "p.S")], "-.json", "p.S", "-std=c++20 --precompile -ftime-trace p.S", &[]),
        (false, &[("-.json", "a.cpp")], "-.json", "a.cpp", "-E -ftime-trace a.cpp", &[]),
        (false, &[("x.json", "a.cpp")], "x.json", "a.cpp", "-E -ftime-trace a.cpp -o x.i", &["x.i"]),
        (true, &[("a.json", "a.cpp")], "a.json", "a.cpp", "-c -ftime-trace a.cpp", &["a.o"]),
        // Wherever the next job ends the trace of the one before.
        (true, &[("a.json", "a.cpp")], "a.json", "a.cpp", "-c -ftime-trace a.cpp b.cpp", &["a.o", "b.o"]),
        (true, &[("a.json", "a.cpp")], "a.json", "a.cpp", "-c -ftime-trace a.cpp p.S", &["a.o", "p.o"]),
        (true, &[("a.json", "a.cpp")], "a.json", "a.cpp", "-c -ftime-trace a.cpp s.s", &["a.o", "s.o"]),
        (true, &[("app-b.json", "b.cpp")], "app-b.json", "b.cpp", "-ftime-trace b.cpp a.cpp -o app", &[]),
        (true, &[("app-b.json", "b.cpp")], "app-b.json", "b.cpp", "-ftime-trace b.cpp -o app", &[]),
        (false, &[("h.h.pch-h.json", "h.h")], "h.h.pch-h.json", "h.h", "-x c++-header -ftime-trace h.h -o h.h.pch", &["h.h.pch"]),
        (false, &[("x.d", "a.cpp")], "x.d", "a.cpp", "-M -MF x.d a.cpp -o y", &[]),
        (false, &[("x.d", "a.cpp")], "x.d", "a.cpp", "-E -MD -MF x.d a.cpp -o x.i", &["x.i"]),
        (false, &[("x.d", "p.S")], "x.d", "p.S", "-S -MD -MF x.d p.S -o p.i", &["p.i"]),
        (false, &[("x.d", "h.h")], "x.d", "h.h", "-MD -MF x.d h.h -o h.pch", &["h.pch"]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-E a.cpp -o x.i -MJ T", &[]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-M a.cpp -o x.d -MJ T", &[]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-fsyntax-only a.cpp -MJ T", &[]),
        // Files named `-`.
        (false, &[("-", "a.cpp")], "-", "a.cpp", "-S -emit-llvm a.cpp -MJ -", &[]),
        (true, &[("-", "a.cpp")], "-", "a.cpp", "a.cpp b.cpp -o -", &[]),
        // A file named `-o`, for every tool that is told its output.
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-c a.cpp -o -o", &[]),
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-S a.cpp -o -o", &[]),
        (false, &[("-o", "a.cpp")], "-o", "a.cpp", "-S -emit-llvm a.cpp -o -o", &[]),
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-c -emit-llvm a.cpp -o -o", &[]),
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-c -flto a.cpp -o -o", &[]),
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-c -g -gz a.cpp -o -o", &[]),
        (true, &[("-o", "a.cpp")], "-o", "a.cpp", "-c -g -gsplit-dwarf a.cpp -o -o", &[]),
        (true, &[("-o", "s.s")], "-o", "s.s", "-c s.s -o -o", &[]),
        (true, &[("-o", "b.cpp")], "-o", "b.cpp", "b.cpp -o -o", &[]),
        // A second job; the first one's outputs are whole.
        (false, &[("b.ll", "a.cpp")], "b.ll", "a.cpp", "-S -emit-llvm a.cpp b.cpp", &["a.ll"]),
        (true, &[("b.o", "a.cpp")], "b.o", "a.cpp", "-c a.cpp b.cpp", &["a.o"]),
        // The input of another group of jobs.
        (false, &[("h.pcm", "a.cpp")], "h.pcm", "a.cpp", "-std=c++20 -fmodule-header h.h a.cpp", &[]),
        // After a header that is not found.
        (false, &[("h.pcm", "h.h")], "h.pcm", "h.h", "-std=c++20 -c -x c++-user-header none.h -x c++-header-unit-header h.h", &[]),
        // The header its job finds.
        (false, &[], "quote/i.h", "quote/i.h", "-std=c++20 -iquote quote -Iangle -x c++-user-header i.h -o quote/i.h", &[]),
        (false, &[], "angle/i.h", "angle/i.h", "-std=c++20 -iquote quote -Iangle -x c++-system-header i.h -o angle/i.h", &[]),
        // Written by `llc` and by `opt`, beside the object.
        (true, &[("a.dwo", "a.cpp")], "a.dwo", "a.cpp", "-c -g -gsplit-dwarf a.cpp", &[]),
        (true, &[("app-b.dwo", "b.cpp")], "app-b.dwo", "b.cpp", "-g -gsplit-dwarf b.cpp -o app", &[]),
        (true, &[], "/d.gcno", "d.gcno", "-S -emit-llvm -fprofile-arcs -ftest-coverage -x c++ d.gcno", &[]),
        (true, &[("a.gcno", "a.cpp")], "/a.gcno", "a.cpp", "-c --coverage a.cpp", &[]),
        (true, &[("x.gcno", "a.cpp")], "/x.gcno", "a.cpp", "-c -fprofile-arcs -ftest-coverage a.cpp -o x.o", &[]),
        (true, &[("a.gcno", "a.cpp")], "/a.gcno", "a.cpp", "-S --coverage a.cpp", &[]),
        (true, &[("b.gcno", "a.cpp")], "/b.gcno", "a.cpp", "-c --coverage a.cpp b.cpp", &["a.o", "a.gcno"]),
        (true, &[("app-b.gcno", "b.cpp")], "/app-b.gcno", "b.cpp", "--coverage a.cpp b.cpp -o app", &["app-a.gcno"]),
        (true, &[("a.o", "a.cpp")], "a.o", "a.cpp", "-c -g -gz a.cpp", &[]),
        (true, &[("a.bc", "a.cpp")], "a.bc", "a.cpp", "-c -emit-llvm a.cpp", &[]),
        (true, &[("a.o", "a.cpp")], "a.o", "a.cpp", "-c -flto a.cpp", &[]),
        (true, &[("a.o", "a.cpp")], "a.o", "a.cpp", "-c -flto=thin -Xclang -disable-llvm-passes a.cpp", &[]),
        // kiln's own switch for its tests.
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-S -emit-llvm -fkiln-written-ref-keys -fkiln-discard-trials-log=T a.cpp", &[]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-fsyntax-only -fkiln-written-ref-keys -fkiln-discard-trials-log=T a.cpp", &[]),
        (false, &[("T", "h.h")], "T", "h.h", "-x c++-header -fkiln-written-ref-keys -fkiln-discard-trials-log=T h.h -o x.pch", &[]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-fsyntax-only -fconstexpr-report=T a.cpp", &[]),
        (false, &[("T", "a.cpp")], "T", "a.cpp", "-fsyntax-only -fconstexpr-profile=T a.cpp", &[]),
    ];
    let tools = tools();
    for (_, links, out, input, line, made) in forms.iter().filter(|f| tools || !f.0) {
        let d = linked("out-written", links);
        // The notes file is absolute.
        let abs = format!("{}{out}", d.display());
        let out = if out.starts_with('/') { &abs } else { *out };
        refused(&d, line, out, input, || {
            output(in_dir(Command::new(kilnpp()), &d).args(words(line)))
        });
        for file in *made {
            let size = std::fs::metadata(d.join(file)).map_or(0, |m| m.len());
            assert!(size > 0, "{line}: no {file}");
        }
    }
}

/// A refused output of a compile keeps the link from running.
#[test]
fn no_link_runs_after_a_refused_output() {
    if !tools() {
        return;
    }
    for (link, options) in [
        ("T", "-MJ T"),
        ("T", "-MD -MF T"),
        ("app-a.json", "-ftime-trace"),
        ("app-b.json", "-ftime-trace"),
        ("app-a.gcno", "--coverage"),
        ("app-a.dwo", "-g -gsplit-dwarf"),
        ("T", "-fconstexpr-report=T"),
        ("T", "-fconstexpr-profile=T"),
        ("T", "-fkiln-written-ref-keys -fkiln-discard-trials-log=T"),
    ] {
        let d = linked("out-no-link", &[(link, "b.cpp")]);
        let before = tree(&d);
        let line = format!("a.cpp b.cpp -o app {options}");
        let o = output(in_dir(Command::new(kilnpp()), &d).args(words(&line)));
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{line}: {err}");
        assert!(err.contains("it is the input file b.cpp"), "{line}: {err}");
        kept(&d, &before, &line);
        assert!(!d.join("app").exists(), "{line}: linked");
    }
    // Without the file of `-MJ` no job runs, as with clang, whatever the
    // reason.
    for mj in ["T", "none/t.json"] {
        for line in ["-c a.cpp", "a.cpp -o app", "-E a.cpp -o x.i", "-fsyntax-only -MD a.cpp"] {
            let d = linked("out-no-job", &[("T", "a.cpp")]);
            let before = tree(&d);
            let line = format!("{line} -MJ {mj}");
            let o = output(in_dir(Command::new(kilnpp()), &d).args(words(&line)));
            assert_eq!(o.status.code(), Some(1), "{line}");
            assert_eq!(tree(&d), before, "{line}");
        }
    }
}

/// Files that are no output of a command line, whose failure is never an
/// error: the statistics log leaves an input alone. The scanner's outputs
/// are held against the inputs of the commands it scans.
#[test]
fn the_statistics_log_and_the_scanner_leave_an_input_alone() {
    let d = linked("out-aside", &[("T", "a.cpp")]);
    let before = tree(&d);
    let mut c = in_dir(Command::new(kilnpp()), &d);
    c.args(["-S", "-emit-llvm", "a.cpp"]).env("KILN_STATS_LOG", d.join("T"));
    let o = output(&mut c);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    kept(&d, &before, "statistics log");
    let scan = kilnpp().with_file_name("kiln-scan-deps");
    for (line, want) in [
        ("-- kiln++ -c a.cpp -MD -MF T", "unable to open output file 'T'"),
        ("-o T -- kiln++ -c a.cpp", "cannot open 'T'"),
        ("-format=p1689 -o T -- kiln++ -c a.cpp", "cannot open 'T'"),
    ] {
        let o = output(in_dir(Command::new(&scan), &d).args(words(line)));
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{line}: {err}");
        assert!(err.contains(want) && err.contains("it is the input file a.cpp"), "{line}: {err}");
        kept(&d, &before, line);
    }
}

/// The names of the files under `d`, in order.
fn names(d: &Path) -> Vec<String> {
    tree(d).into_iter().map(|(name, _)| name).collect()
}

/// A command, its outputs besides coverage files, the names (without
/// `.gcno` / `.gcda`) of the coverage files, and the program to run: an
/// output of the command, or `""` to link its outputs, or none.
type Coverage =
    (&'static str, &'static [&'static str], &'static [&'static str], Option<&'static str>);

/// The files of a gcov compile and of a run (WP-6335), as clang 22 and 19
/// name them, for `-fprofile-arcs` alone, `-ftest-coverage` alone (which
/// kiln refuses), both, and `--coverage`: `.gcno` files only with the
/// second, and the same counters, byte for byte, in every row. The runs
/// are skipped where the profile runtime cannot be linked.
#[test]
fn the_files_of_each_coverage_flag() {
    #[rustfmt::skip]
    let rows: &[Coverage] = &[
        ("-c a.cpp", &["a.o"], &["a"], Some("")),
        ("-c a.cpp -o x.o", &["x.o"], &["x"], Some("")),
        ("-S a.cpp", &["a.s"], &["a"], Some("")),
        ("-S -emit-llvm a.cpp", &["a.ll"], &["a"], None),
        ("-c -emit-llvm a.cpp", &["a.bc"], &["a"], None),
        ("a.cpp -o app", &["app"], &["app-a"], Some("app")),
        ("a.cpp", &["a.out"], &["a-a"], Some("a.out")),
        ("-c a.cpp -o sub/x.o", &["sub/x.o"], &["sub/x"], Some("")),
        ("a.cpp -o sub/app", &["sub/app"], &["sub/app-a"], Some("sub/app")),
        ("-c a.cpp b.cpp", &["a.o", "b.o"], &["a", "b"], Some("")),
        ("a.cpp b.cpp -o app", &["app"], &["app-a", "app-b"], Some("app")),
        ("-fprofile-dir=pd -c a.cpp", &["a.o"], &["a"], Some("")),
        ("-fprofile-dir=pd a.cpp b.cpp -o app", &["app"], &["app-a", "app-b"], Some("app")),
        ("-dumpdir sub/q- -MD -c a.cpp", &["a.d", "a.o"], &["sub/q-a"], None),
        ("-O2 -c a.cpp", &["a.o"], &["a"], Some("")),
        ("-g -c a.cpp", &["a.o"], &["a"], Some("")),
        ("-O2 -flto a.cpp b.cpp -o app", &["app"], &["app-a", "app-b"], Some("app")),
        ("-flto=thin -c a.cpp", &["a.o"], &["a"], None),
        ("-fprofile-update=atomic a.cpp -o app", &["app"], &["app-a"], Some("app")),
        ("-fsanitize=address -c a.cpp", &["a.o"], &["a"], None),
        ("-fprofile-instr-generate -c a.cpp", &["a.o"], &["a"], None),
        // No pass runs, so nothing writes notes or counters.
        ("-Xclang -disable-llvm-passes -S -emit-llvm a.cpp", &["a.ll"], &[], None),
        ("-Xclang -disable-llvm-passes -c a.cpp", &["a.o"], &[], Some("")),
        ("-E a.cpp -o a.i", &["a.i"], &[], None),
        ("-fsyntax-only a.cpp", &[], &[], None),
    ];
    if !tools() {
        return;
    }
    let mut runtime = true;
    for (line, outputs, files, program) in rows {
        let mut counters = Vec::new();
        for flags in
            ["-fprofile-arcs", "-ftest-coverage", "-fprofile-arcs -ftest-coverage", "--coverage"]
        {
            let what = format!("{flags} {line}");
            let d = scratch::scratch("out-gcov");
            std::fs::create_dir(d.join("sub")).unwrap();
            std::fs::write(d.join("a.cpp"), COUNTED).unwrap();
            std::fs::write(d.join("b.cpp"), "struct S { S() {} } s;\n").unwrap();
            let kiln = |args: Vec<&str>| {
                let o = output(in_dir(Command::new(kilnpp()), &d).args(args));
                (o.status.code(), String::from_utf8_lossy(&o.stderr).into_owned())
            };
            // The new files, those with the extension `ext` apart.
            let new = |ext: &str| -> (Vec<String>, Vec<String>) {
                tree(&d)
                    .into_iter()
                    .map(|(name, _)| name)
                    .filter(|n| n != "a.cpp" && n != "b.cpp")
                    .partition(|n| !n.ends_with(ext))
            };
            let none = Vec::<String>::new();
            let (code, err) = kiln([words(flags), words(line)].concat());
            if flags == "-ftest-coverage" {
                assert_eq!(code, Some(1), "{what}");
                assert!(err.contains("is not supported by kiln"), "{what}: {err}");
                assert_eq!(new(""), (none.clone(), none), "{what}");
                continue;
            }
            let lib = |err: &str| err.contains("libclang_rt.profile");
            if code != Some(0) && lib(&err) {
                eprintln!("skipping {what}: no profile runtime");
                runtime = false;
                continue;
            }
            assert_eq!((code, err.as_str()), (Some(0), ""), "{what}");
            let notes = flags != "-fprofile-arcs";
            let named = |ext| files.iter().map(|f| format!("{f}{ext}")).collect::<Vec<_>>();
            let gcno = if notes { named(".gcno") } else { none };
            let made = outputs.iter().map(ToString::to_string).collect::<Vec<_>>();
            assert_eq!(new(".gcno"), (made, gcno), "{what}");
            let dir = std::fs::canonicalize(&*d).unwrap().display().to_string();
            if let Ok(ir) = std::fs::read_to_string(d.join("a.ll")) {
                let notes = match (notes, files.is_empty()) {
                    (true, _) => format!("{dir}/a.gcno"),
                    (false, false) => "/dev/null".to_owned(),
                    (false, true) => String::new(),
                };
                let want = format!("!{{!\"{notes}\", !\"{dir}/a.gcda\", ");
                assert!(ir.contains(&want), "{what}: no {want}");
            }
            let Some(program) = program.filter(|_| runtime) else { continue };
            let program = if program.is_empty() {
                let (code, err) = kiln([&["--coverage", "-o", "prog"], *outputs].concat());
                if code != Some(0) && lib(&err) {
                    eprintln!("skipping the runs: no profile runtime");
                    runtime = false;
                    continue;
                }
                assert_eq!((code, err.as_str()), (Some(0), ""), "{what}");
                "prog"
            } else {
                program
            };
            let o = output(&mut in_dir(Command::new(d.join(program)), &d));
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!((o.status.code(), &*err), (Some(0), ""), "{what}");
            // Under `-fprofile-dir=` the whole path is below the directory.
            let mut gcda = named(".gcda");
            if line.contains("-fprofile-dir=pd") {
                gcda = gcda.iter().map(|f| format!("pd{dir}/{f}")).collect();
            }
            assert_eq!(new(".gcda").1, gcda, "{what}");
            let bytes: Vec<_> = gcda.iter().map(|f| std::fs::read(d.join(f)).unwrap()).collect();
            assert!(bytes.iter().all(|b| !b.is_empty()), "{what}");
            counters.push((what, bytes));
        }
        for (what, bytes) in &counters {
            assert!(*bytes == counters[0].1, "{what}: not the counters of {}", counters[0].0);
        }
    }
    // clang does not know the option either.
    let d = linked("out-gcov", &[]);
    let line = "-fprofile-arcs -fprofile-note=n.gcno -c a.cpp";
    let o = output(in_dir(Command::new(kilnpp()), &d).args(words(line)));
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(1), "{err}");
    assert!(err.contains("unknown argument: '-fprofile-note=n.gcno'"), "{err}");
}

/// A program whose arcs run different numbers of times.
const COUNTED: &str = "\
int f(int x) {
  int s = 0;
  for (int i = 0; i < x; ++i)
    if (i & 1) s += i; else s -= 1;
  return s;
}
int main() { return f(10) == 20 ? 0 : 3; }
";

/// `kiln-scan-deps` holds each file it writes against the inputs of all
/// commands of the database, earlier and later ones, and against the
/// database itself.
#[test]
fn a_scan_keeps_the_inputs_of_every_command() {
    let scan = kilnpp().with_file_name("kiln-scan-deps");
    let unable = |out: &str| format!("unable to open output file '{out}'");
    let cannot = |out: &str| format!("cannot open '{out}'");
    let (none, mf) = (String::new(), " -MD -MF T".to_owned());
    let forms: &[(&str, [&String; 2], &str, String, &str)] = &[
        // A later command's input, an earlier one's, its own.
        ("b.cpp", [&mf, &none], "", unable("T"), "b.cpp"),
        ("a.cpp", [&none, &mf], "", unable("T"), "a.cpp"),
        ("a.cpp", [&mf, &none], "", unable("T"), "a.cpp"),
        ("compile_commands.json", [&none, &mf], "", unable("T"), "compile_commands.json"),
        // The scanner's own output.
        ("a.cpp", [&none, &none], "-o T", cannot("T"), "a.cpp"),
        ("b.cpp", [&none, &none], "-o T", cannot("T"), "b.cpp"),
        ("b.cpp", [&none, &none], "-o a.cpp", cannot("a.cpp"), "a.cpp"),
        ("compile_commands.json", [&none, &none], "-o T", cannot("T"), "compile_commands.json"),
    ];
    for format in ["make", "p1689", "experimental-full"] {
        for (to, [a, b], opts, want, input) in forms {
            let d = linked("out-scan", &[("T", to)]);
            let entry = |file: &str, more: &str| {
                let dir = d.display();
                format!(
                    r#"{{"directory": "{dir}", "file": "{file}", "command": "kiln++ -c {file}{more}"}}"#
                )
            };
            let db = format!("[{}, {}]", entry("a.cpp", a), entry("b.cpp", b));
            std::fs::write(d.join("compile_commands.json"), db).unwrap();
            let before = tree(&d);
            let line =
                format!("-format={format} -compilation-database compile_commands.json {opts}");
            let o = output(in_dir(Command::new(&scan), &d).args(words(&line)));
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(o.status.code(), Some(1), "{line}, T -> {to}: {err}");
            let input = format!("it is the input file {input}");
            assert!(err.contains(want) && err.contains(&input), "{line}, T -> {to}: {err}");
            kept(&d, &before, &line);
        }
    }
    // A command that cannot be scanned has an input too, and so have the
    // others.
    let d = linked("out-scan", &[("T", "a.cpp"), ("U", "b.cpp")]);
    let dir = d.display();
    let entry = |cmd: &str| {
        let file = cmd.rsplit(' ').next().unwrap();
        format!(r#"{{"directory": "{dir}", "file": "{file}", "command": "kiln++ {cmd}"}}"#)
    };
    let db = format!("[{}, {}]", entry("-c a.cpp"), entry("--driver-mode=cl -c b.cpp"));
    std::fs::write(d.join("db.json"), db).unwrap();
    let before = tree(&d);
    for (line, input) in [
        ("-format=p1689 -compilation-database db.json -o T", "a.cpp"),
        ("-format=p1689 -compilation-database db.json -o U", "b.cpp"),
        ("-format=p1689 -o T -- kiln++ --driver-mode=cl -c a.cpp", "a.cpp"),
    ] {
        let o = output(in_dir(Command::new(&scan), &d).args(words(line)));
        let err = String::from_utf8_lossy(&o.stderr);
        assert_eq!(o.status.code(), Some(1), "{line}: {err}");
        assert!(err.contains(&format!("it is the input file {input}")), "{line}: {err}");
        kept(&d, &before, line);
    }
    // So has one whose directory cannot be entered.
    let line = "-format=p1689 -compilation-database db.json -o";
    for (cmd, out) in [
        (format!("-c {dir}/a.cpp"), "T"),
        (format!("-c {dir}/a.cpp"), "a.cpp"),
        (format!("-working-directory={dir} -c a.cpp"), "T"),
    ] {
        for no_dir in ["none", "b.cpp"] {
            let db = format!(
                r#"[{}, {{"directory": "{dir}/{no_dir}", "file": "a.cpp", "command": "kiln++ {cmd}"}}]"#,
                entry("-c b.cpp")
            );
            std::fs::write(d.join("db.json"), db).unwrap();
            let before = tree(&d);
            let o = output(in_dir(Command::new(&scan), &d).args(words(line)).arg(out));
            let err = String::from_utf8_lossy(&o.stderr);
            assert_eq!(o.status.code(), Some(1), "{cmd}, -o {out}: {err}");
            assert!(err.contains("cannot change to directory"), "{cmd}, -o {out}: {err}");
            assert!(err.contains("it is the input file "), "{cmd}, -o {out}: {err}");
            kept(&d, &before, &cmd);
        }
    }
}

/// `-` as an input is standard input, not a file of that name, which an
/// output may be.
#[test]
fn standard_input_is_not_a_file_named_dash() {
    let d = linked("out-stdin", &[("x", "-")]);
    std::fs::write(d.join("-"), "OLD").unwrap();
    for line in ["-S -emit-llvm -x c++ - -o x", "-E -x c++ - -o x"] {
        let source = std::fs::File::open(d.join("a.cpp")).unwrap();
        let o = in_dir(Command::new(kilnpp()), &d).args(words(line)).stdin(source).output();
        let o = o.unwrap();
        assert!(o.status.success(), "{line}: {}", String::from_utf8_lossy(&o.stderr));
        let text = std::fs::read_to_string(d.join("-")).unwrap();
        assert!(
            text.contains(if line.contains("-E") { "int f" } else { "define" }),
            "{line}: {text}"
        );
        assert!(is_link(&d.join("x")), "{line}");
    }
}
