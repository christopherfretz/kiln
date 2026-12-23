//! Variables of static and thread storage whose initializer uses something
//! that is only defined after them (spec/ast.md §25.1, WP-5584): a
//! `constexpr` function, a `const` object, a friend defined by a later
//! instantiation. Whether such a variable is constant-initialized is
//! decided where it is declared, not with the later definitions visible,
//! and once per variable where the instantiations of a template share one
//! initializer.
//!
//! `late_definition_init/*.cpp` are the programs and
//! `late_definition_init/table.txt` the answers, one line per program:
//!
//! ```text
//! name | exit code | static data | static-init words
//! ```
//!
//! The exit code and the static data (each variable's initial value, the
//! number of dynamic initializer functions and of guard variables) are
//! those of clang 19 and 22, which agree on every program here. A line
//! `name ! static data ! why` lists a program whose static data kiln
//! emits differently. The words are the recorded facts
//! (`-fkiln-static-init-facts`) in the order of the dump.
#![forbid(unsafe_code)]

mod scratch;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

const TRIPLE: &str = "--target=x86_64-unknown-linux-gnu";
const FACTS: &str = "-fkiln-static-init-facts";

struct Row {
    name: String,
    exit: i32,
    data: String,
    words: String,
}

fn dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/late_definition_init")
}

fn rows() -> Vec<Row> {
    let table = std::fs::read_to_string(dir().join("table.txt")).unwrap();
    let mut rows = Vec::new();
    let mut deviations = BTreeMap::new();
    for l in table.lines().filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let [name, data, _why] = l.split(" ! ").collect::<Vec<_>>()[..] {
            deviations.insert(name.to_owned(), data.to_owned());
            continue;
        }
        let [name, exit, data, words] = l.split(" | ").collect::<Vec<_>>()[..] else {
            panic!("table.txt: {l}")
        };
        rows.push(Row {
            name: name.to_owned(),
            exit: exit.parse().unwrap(),
            data: data.to_owned(),
            words: words.to_owned(),
        });
    }
    for r in &mut rows {
        if let Some(data) = deviations.remove(&r.name) {
            assert_ne!(r.data, data, "{}: a deviation that is none", r.name);
            r.data = data;
        }
    }
    assert!(deviations.is_empty(), "deviations without a program: {deviations:?}");
    rows
}

/// Runs `f` on every row, in parallel, and reports what each returned.
fn each(f: impl Fn(&Row) -> Vec<String> + Sync) {
    let rows = rows();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(8);
    let mut bad: Vec<String> = std::thread::scope(|s| {
        let workers: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let mut out = Vec::new();
                    while let Some(r) = rows.get(next.fetch_add(1, Ordering::Relaxed)) {
                        out.extend(f(r).into_iter().map(|e| format!("{}: {e}", r.name)));
                    }
                    out
                })
            })
            .collect();
        workers.into_iter().flat_map(|w| w.join().unwrap()).collect()
    });
    bad.sort();
    assert!(bad.is_empty(), "{} wrong answers:\n{}", bad.len(), bad.join("\n"));
}

fn source(r: &Row) -> String {
    dir().join(format!("{}.cpp", r.name)).to_str().unwrap().to_owned()
}

fn kiln(args: &[&str]) -> Command {
    let mut c = Command::new(Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++"));
    c.args(["-std=c++20", "-w"]).args(args);
    c
}

fn output(args: &[&str]) -> String {
    let o = kiln(args).output().unwrap();
    assert!(o.status.success(), "{args:?}: {}", String::from_utf8_lossy(&o.stderr));
    String::from_utf8(o.stdout).unwrap()
}

/// The static data of `ir`: each variable's initial value, sorted, then the
/// numbers of dynamic initializer functions and of guard variables.
fn data(ir: &str) -> String {
    let mut out = Vec::new();
    let (mut dynamic, mut guards) = (0, 0);
    for l in ir.lines() {
        if l.starts_with("define") && l.contains("@__cxx_global_var_init") {
            dynamic += 1;
        }
        let Some((name, rest)) = l.strip_prefix('@').and_then(|l| l.split_once(" = ")) else {
            continue;
        };
        if name.starts_with("_ZGV") {
            guards += 1;
        }
        if [".str", "_ZT", "_ZGV", "__", "llvm."].iter().any(|p| name.starts_with(p)) {
            continue;
        }
        let end = [", align", ", comdat", ", section"].iter().filter_map(|c| rest.find(c)).min();
        let rest = &rest[..end.unwrap_or(rest.len())];
        let start = ["global ", "constant "].iter().filter_map(|k| rest.find(k)).min();
        out.push(format!("{name}={}", &rest[start.unwrap_or(rest.len())..]));
    }
    out.sort();
    out.push(format!("init {dynamic}"));
    out.push(format!("guard {guards}"));
    out.join("; ")
}

#[test]
fn every_program_has_a_row() {
    let mut files: Vec<_> = std::fs::read_dir(dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .map(|p| p.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    files.sort();
    let mut names: Vec<_> = rows().into_iter().map(|r| r.name).collect();
    names.sort();
    assert_eq!(files, names);
}

/// The emitted static data is clang's, at both compatibility levels, with
/// the facts recorded or not.
#[test]
fn static_data() {
    each(|r| {
        let mut bad = Vec::new();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            for facts in [None, Some(FACTS)] {
                let mut a = vec![TRIPLE, level, "-S", "-emit-llvm", "-o", "-"];
                a.extend(facts);
                let src = source(r);
                a.push(&src);
                let got = data(&output(&a));
                if got != r.data {
                    bad.push(format!("{level} {facts:?}\n  want {}\n  got  {got}", r.data));
                }
            }
        }
        bad
    });
}

/// The programs run to clang's exit code, optimized or not.
#[test]
fn exit_codes() {
    let dir = scratch::scratch("late_definition_init");
    each(|r| {
        let mut bad = Vec::new();
        for (i, a) in [
            ["-fclang-compat=22", "-O0"].as_slice(),
            &["-fclang-compat=22", "-O2"],
            &["-fclang-compat=22", "-O2", FACTS],
            &["-fclang-compat=19", "-O0", FACTS],
            &["-fclang-compat=19", "-O2"],
        ]
        .into_iter()
        .enumerate()
        {
            let exe = dir.join(format!("{}.{i}", r.name));
            let src = source(r);
            let mut args = a.to_vec();
            args.extend([src.as_str(), "-o", exe.to_str().unwrap()]);
            output(&args);
            let got = Command::new(&exe).status().unwrap().code();
            if got != Some(r.exit) {
                bad.push(format!("{a:?}: exit {got:?}, want {}", r.exit));
            }
            std::fs::remove_file(&exe).unwrap();
        }
        bad
    });
}

/// The recorded words, at both compatibility levels.
#[test]
fn recorded_words() {
    each(|r| {
        let mut bad = Vec::new();
        for level in ["-fclang-compat=22", "-fclang-compat=19"] {
            let src = source(r);
            let dump = output(&[TRIPLE, level, "-fsyntax-only", FACTS, "-fdump-ast", &src]);
            let word = |l: &str, key: &str| {
                l.split_once(key).map(|(_, x)| x.split(' ').next().unwrap().to_owned())
            };
            let got: Vec<_> = dump
                .lines()
                .filter(|l| l.contains("VarDecl") || l.contains("VarTemplateSpecialization"))
                .filter_map(|l| {
                    let init = word(l, " static-init=")?;
                    let destroy = word(l, " static-destroy=").unwrap_or_else(|| "-".to_owned());
                    let name = l.split(" '").next()?.rsplit(' ').next()?;
                    Some(format!("{name} {init}/{destroy}"))
                })
                .collect();
            let got = got.join(", ");
            if got != r.words {
                bad.push(format!("{level}\n  want {}\n  got  {got}", r.words));
            }
        }
        bad
    });
}

/// A program split after any of its lines into a precompiled header and
/// the rest compiles as it does with the header included as text: what was
/// decided at a declaration of the prefix is kept in the snapshot.
#[test]
fn precompiled_prefix() {
    let dir = scratch::scratch("late_definition_init_pch");
    each(|r| {
        let mut bad = Vec::new();
        let text = std::fs::read_to_string(source(r)).unwrap();
        let lines: Vec<&str> = text.split_inclusive('\n').collect();
        let file = |ext: &str| dir.join(format!("{}.{ext}", r.name)).to_str().unwrap().to_owned();
        let (header, pch, main) = (file("h"), file("pch"), file("cpp"));
        for n in 1..lines.len() {
            std::fs::write(&header, lines[..n].concat()).unwrap();
            std::fs::write(&main, lines[n..].concat()).unwrap();
            output(&[TRIPLE, "-x", "c++-header", &header, "-o", &pch]);
            let ir = |how: &str, prefix: &str| {
                output(&[TRIPLE, how, prefix, "-S", "-emit-llvm", "-o", "-", &main])
            };
            let (as_text, as_pch) = (ir("-include", &header), ir("-include-pch", &pch));
            if as_text != as_pch {
                bad.push(format!(
                    "{n} lines precompiled\n  text {}\n  pch  {}",
                    data(&as_text),
                    data(&as_pch)
                ));
            }
        }
        bad
    });
}

/// In a unit of a named module clang waits for the end of the unit, where
/// the later definition is seen (55), but keeps the failed evaluation of a
/// variable it looks at before (0, a dynamic initializer): at level 22 one
/// of internal or inline linkage and a static local, at level 19 none in an
/// interface unit.
#[test]
fn module_units() {
    let dir = scratch::scratch("late_definition_init_module");
    let late = "constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }";
    for (name, form, use_, at_22) in [
        ("ext", "extern const int v; const int v=f(0);", "&v", 55),
        ("internal", "static const int v=f(0);", "&v", 0),
        ("inline", "inline const int v=f(0);", "&v", 0),
        ("member", "struct S{ static const int v; }; const int S::v=f(0);", "&S::v", 55),
        ("local", "const int*g(){ static const int v=f(0); return &v; }", "g()", 0),
    ] {
        let (decl, use_) =
            (format!("constexpr int f(int); {form}"), format!("int use(){{ return *{use_}; }}"));
        for (unit, text) in [
            ("purview", format!("export module A;\n{decl}\n{use_}\n{late}\n")),
            (
                "global",
                format!(
                    "module;\n# 1 \"h.h\" 1\n{decl}\n{late}\n# 4 \"m.cppm\" 2\nexport module A;\n\
                     export {use_}\n"
                ),
            ),
        ] {
            let src = dir.join(format!("{name}-{unit}.cppm"));
            std::fs::write(&src, text).unwrap();
            for (level, want) in [("-fclang-compat=22", at_22), ("-fclang-compat=19", 55)] {
                let src = src.to_str().unwrap();
                let ir = output(&[TRIPLE, level, "-S", "-emit-llvm", "-o", "-", src]);
                let got = data(&ir);
                let v = got
                    .split("; ")
                    .find(|v| v.starts_with("v=") || v.contains("1v"))
                    .unwrap_or(&got);
                assert!(v.ends_with(&format!(" i32 {want}")), "{name} {unit} {level}: {got}");
            }
        }
    }
}
