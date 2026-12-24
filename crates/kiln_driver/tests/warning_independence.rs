//! No fact depends on a warning option (spec/ast.md §30, WP-5810). Each
//! program of `warning_independence/` is compiled under every option set
//! of [`SETS`], at both levels of `-fclang-compat=`. The dumps (the AST with ids and
//! static-initialization facts, the written references with their keys,
//! the extents), the IR and both exit statuses must be byte for byte
//! those of the first set, and the answer must be the one the file names.
//! Only the diagnostics may differ.
//!
//! A program's leading comments:
//! - `// args:` its own options, before the set's;
//! - `// expect:` `fact <variable> <word>`, `ir <text>`, `accepted` or
//!   `rejected`, under every set;
//! - `// twin: no`: its `#pragma GCC` decides whether it is accepted.
//!   Every other program with such a pragma (its own or its header's) must
//!   give the same output when the pragma is one that means nothing.
//!
//! The target is pinned: ids and IR follow it. Nothing is linked or run.
//!
//! The answers were checked by building and running each program (exit
//! status 7: `k` calls `run`; `pragma_va_arg` compiled only) under its own
//! options, with the headers in `-I` and in `-isystem`:
//! - g++ 14 and 16.1 give every answer named here; g++ 13 gives all but the
//!   two C++26 ones, a standard it does not have.
//! - clang 19 and 22 give the others, but have 6 for `client_none`,
//!   `client_sizeof`, `reader_never_constant_cxx23` and, in `-isystem`
//!   only, `reader_never_constant_header`: they evaluate `m` again after
//!   `v` is defined, unless something has asked before (spec/ast.md
//!   §25.1). They reject `reader_message` by default and give 7 with
//!   `-Wno-invalid-static-assert-message`.
#![forbid(unsafe_code)]

mod scratch;

use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, Stdio};

/// The headers are in `inc`. The first set is the reference.
const SETS: [&str; 10] = [
    "-I inc",
    "-I inc -w",
    "-I inc -Wall -Wextra",
    "-I inc -Weverything",
    "-I inc -Wno-everything",
    "-I inc -Wno-error",
    "-I inc -Wno-integer-overflow -Wno-invalid-constexpr -Wno-float-conversion",
    "-isystem inc",
    "-isystem inc -w",
    "-isystem inc -Weverything -Wsystem-headers",
];

/// Sets that may reject a program, through a diagnostic printed as an
/// error: the dumps are still those of the reference.
const ERROR_SETS: [&str; 4] = [
    "-I inc -Werror",
    "-I inc -Weverything -Werror",
    "-I inc -Werror=integer-overflow -Werror=invalid-static-assert-message",
    "-isystem inc -Weverything -Werror",
];

const DUMPS: &str = "-fsyntax-only -fkiln-static-init-facts -fdump-ast=all-files,ids,implicit \
    -fkiln-written-ref-keys -fkiln-dump-written-refs -fkiln-clause-extents \
    -fkiln-dump-decl-extents -fkiln-dump-expr-extents -fkiln-dump-stmt-extents";
const IR: &str = "-O0 -S -emit-llvm -o -";

struct Out {
    status: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs `kiln++` in `dir` with the words of `args`: names in the output
/// are relative, so two directories with the same files give the same text.
fn kiln(dir: &Path, args: &[&str]) -> Out {
    let o = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"))
        .arg("--target=x86_64-unknown-linux-gnu")
        .args(args.iter().flat_map(|a| a.split_whitespace()))
        .current_dir(dir)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let out = Out {
        status: o.status.code(),
        stdout: String::from_utf8(o.stdout).unwrap(),
        stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
    };
    assert!(matches!(out.status, Some(0 | 1)), "{args:?}: {:?}\n{}", o.status, out.stderr);
    out
}

/// What a client can see of one program under one option set.
struct Answer {
    dump: Out,
    ir: Out,
}

impl Answer {
    fn new(dir: &Path, name: &str, set: &str, own: &str, level: &str) -> Answer {
        let run = |what| kiln(dir, &[own, set, level, what, name]);
        Answer { dump: run(DUMPS), ir: run(IR) }
    }

    /// The first difference from `other`.
    fn difference(&self, other: &Answer) -> Option<String> {
        for (what, a, b) in [("dump", &self.dump, &other.dump), ("IR", &self.ir, &other.ir)] {
            if a.status != b.status {
                return Some(format!("{what}: exit status {:?}, not {:?}", b.status, a.status));
            }
            if let Some(d) = first_difference(&a.stdout, &b.stdout) {
                return Some(format!("{what}: {d}"));
            }
        }
        None
    }

    /// Whether this is the answer the program's `// expect:` names.
    fn is(&self, expect: &str) -> bool {
        let accepted = self.dump.status == Some(0) && self.ir.status == Some(0);
        let words: Vec<&str> = expect.split_whitespace().collect();
        match words[..] {
            ["accepted"] => accepted,
            ["rejected"] => self.dump.status == Some(1) && self.ir.status == Some(1),
            ["fact", variable, word] => {
                let (name, fact) = (format!(" {variable} 'int'"), format!("static-init={word}"));
                let mut lines = self.dump.stdout.lines().filter(|l| l.contains("VarDecl"));
                accepted && lines.any(|l| l.contains(&name) && l.contains(&fact))
            }
            ["ir", ..] => accepted && self.ir.stdout.contains(&expect["ir ".len()..]),
            _ => panic!("unknown expectation: {expect}"),
        }
    }
}

fn first_difference(a: &str, b: &str) -> Option<String> {
    if a == b {
        return None;
    }
    let (mut x, mut y) = (a.lines(), b.lines());
    loop {
        match (x.next(), y.next()) {
            (None, None) => return Some("line ends differ".to_owned()),
            (x, y) if x == y => {}
            (x, y) => {
                return Some(format!("\n    - {}\n    + {}", x.unwrap_or(""), y.unwrap_or("")));
            }
        }
    }
}

/// The value of the leading comment `// <key>:` of `text`.
fn comment<'t>(text: &'t str, key: &str) -> Option<&'t str> {
    let mut head = text.lines().map_while(|l| l.strip_prefix("// "));
    head.find_map(|l| l.strip_prefix(key)?.strip_prefix(": "))
}

const GROUPS: [&str; 5] = ["client_", "form_", "pragma_", "reader_", "variable_"];

/// The programs and headers, by name.
fn files() -> Vec<(String, String)> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/warning_independence");
    let mut v: Vec<(String, String)> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .map(|p| {
            let name = p.file_name().unwrap().to_str().unwrap().to_owned();
            (name, std::fs::read_to_string(p).unwrap())
        })
        .collect();
    v.sort();
    v
}

fn is_header(name: &str) -> bool {
    Path::new(name).extension().is_some_and(|e| e == "h")
}

/// Checks the programs whose names start with `group`.
fn check(group: &str) {
    let s = scratch::scratch(&format!("warning-independence-{group}"));
    let files = files();
    // The same files twice: as written, and with pragmas of the same length
    // that mean nothing.
    for dir in ["written", "twin"] {
        std::fs::create_dir_all(s.join(dir).join("inc")).unwrap();
        for (name, text) in &files {
            let sub = if is_header(name) { "inc" } else { "" };
            let text = if dir == "twin" {
                text.replace("#pragma GCC ", "#pragma QCC ")
            } else {
                text.clone()
            };
            std::fs::write(s.join(dir).join(sub).join(name), text).unwrap();
        }
    }
    let (written, twin) = (s.join("written"), s.join("twin"));
    let mut bad = String::new();
    for (name, text) in files.iter().filter(|(n, _)| n.starts_with(group)) {
        let own = comment(text, "args").unwrap();
        let expect = comment(text, "expect").unwrap();
        let has_pragma = text.contains("#pragma GCC ")
            || files.iter().any(|(header, t)| {
                t.starts_with("#pragma GCC ") && text.contains(&format!("#include <{header}>"))
            });
        let has_twin = has_pragma && comment(text, "twin").is_none();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let mut report = |dir: &Path, set: &str, what: &str| {
                let which = if dir == twin { " (twin)" } else { "" };
                writeln!(bad, "{name}{which}: kiln++ {own} {set} {level}: {what}").unwrap();
            };
            let reference = Answer::new(&written, name, SETS[0], own, level);
            if !reference.is(expect) {
                report(&written, SETS[0], &format!("not `{expect}`\n{}", reference.dump.stderr));
            }
            let mut same = |dir: &Path, set: &str| {
                let a = Answer::new(dir, name, set, own, level);
                if let Some(d) = reference.difference(&a) {
                    report(dir, set, &d);
                }
            };
            for set in &SETS[1..] {
                same(&written, set);
            }
            if has_twin {
                for set in [SETS[0], SETS[1], SETS[3], SETS[4]] {
                    same(&twin, set);
                }
            }
            for set in ERROR_SETS {
                let o = kiln(&written, &[own, set, level, DUMPS, name]);
                if let Some(d) = first_difference(&reference.dump.stdout, &o.stdout) {
                    report(&written, set, &format!("dump: {d}"));
                }
                if (o.status == Some(1)) != o.stderr.contains("error: ") {
                    report(&written, set, "the exit status is not that of the diagnostics");
                }
            }
        }
    }
    assert!(bad.is_empty(), "an answer depends on a warning option, or is wrong:\n{bad}");
}

/// The programs of the first report: what reads `m` before `v` is defined.
#[test]
fn a_read_before_the_definition() {
    check("client_");
}

/// A `constexpr` and a `constinit` reader, and `m` in a header that is a
/// system header or not.
#[test]
fn constexpr_constinit_and_system_headers() {
    check("form_");
}

/// `#pragma GCC diagnostic` around the read.
#[test]
fn diagnostic_pragmas() {
    check("pragma_");
}

/// One program per analysis that evaluates for a warning's sake.
#[test]
fn each_warning_that_evaluates() {
    check("reader_");
}

/// The same for the other kinds of variables.
#[test]
fn each_kind_of_variable() {
    check("variable_");
}

/// Every program is in a group, and has its expectation.
#[test]
fn every_program_is_checked() {
    let files = files();
    for (name, text) in files.iter().filter(|(n, _)| !is_header(n)) {
        assert!(GROUPS.iter().any(|g| name.starts_with(g)), "{name}: no test runs it");
        assert!(comment(text, "expect").is_some(), "{name}: no expectation");
    }
    for g in GROUPS {
        assert!(files.iter().any(|(n, _)| n.starts_with(g)), "{g}: no program");
    }
}
