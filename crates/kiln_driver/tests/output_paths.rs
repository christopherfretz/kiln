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

/// [`run`] with the output `out` in place of `T`.
#[track_caller]
fn run_to(d: &Path, k: &Kind, out: &str) -> Output {
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let mut c = Command::new(kilnpp);
    let args = k.args.iter().map(|a| match a.strip_suffix('T') {
        Some(option) if option.is_empty() || option.ends_with('=') => format!("{option}{out}"),
        _ => (*a).to_owned(),
    });
    c.args(args).current_dir(d).env_remove("KILN_BACKEND").env_remove("KILN_STATS_LOG");
    output(&mut c)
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

fn kinds() -> impl Iterator<Item = &'static Kind> {
    let tools = have("llc-19") && have("opt-19") && have("clang++-19");
    if !tools {
        eprintln!("skipping the outputs of LLVM's tools: llc-19 / opt-19 / clang++-19 not found");
    }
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
