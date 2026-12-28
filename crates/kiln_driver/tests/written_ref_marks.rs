//! WP-3918: the written-reference table's lookup-time marks (spec/ast.md
//! §18.17) end to end through `kiln++`. No C++ standard section applies
//! beyond [basic.lookup], [cpp.include] and [module.import]: a mark
//! records when the lookup that made a row ran; it changes no row.
//!
//! - The sub-switch `-fkiln-written-ref-marks` changes no line of the
//!   dump but its own fields and lines, on every compiling file of the
//!   corpus.
//! - Rows merged from a module image print `mark=imported`.
//! - A precompiled prefix made without marks, restored by a compile that
//!   records them, gives its rows `mark=none`; one made with marks gives
//!   the dump of the same prefix as an `-include`.
#![forbid(unsafe_code)]

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

const MARKS: &str = "-fkiln-written-ref-marks";
const RAW: &[(&str, &str)] = &[("KILN_WREF_RAW", "1")];

fn kilnpp() -> PathBuf {
    Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++")
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/conformance/written_refs")
}

fn scratch(name: &str) -> PathBuf {
    let d = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("kiln-ref-marks-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(dir: &Path, args: &[&str]) -> Out {
    kiln_env(dir, args, &[])
}

fn kiln_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Out {
    let o = Command::new(kilnpp())
        .args(args)
        .current_dir(dir)
        .env("KILN_SNAP_TIMING", "1")
        .envs(env.iter().copied())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&o.stderr).into_owned();
    assert!(!stderr.contains("panicked"), "kiln++ {args:?} panicked:\n{stderr}");
    Out {
        code: o.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
        stderr,
    }
}

/// The `-std=` and `args:` flags of a corpus file's directives, without
/// the marks sub-switch (replaced by the table's own switch).
fn flags(src: &str) -> Vec<String> {
    let mut std = "c++26".to_owned();
    let mut out = Vec::new();
    for l in src.lines() {
        if let Some(s) = l.strip_prefix("//@ std:") {
            s.trim().clone_into(&mut std);
        } else if let Some(a) = l.strip_prefix("//@ args:") {
            // `%{test_dir}` is the test's directory, as the harness
            // substitutes it (spec/harness.md); no other placeholder is
            // expected here.
            // A relative `-I` path is the harness's, which runs from the
            // repository root; this test runs kiln++ elsewhere.
            let dir = corpus().display().to_string();
            let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
            let mut after_i = false;
            out.extend(a.split_whitespace().map(|a| {
                let a = a.replace("%{test_dir}", &dir);
                assert!(
                    !a.contains("%{"),
                    "a harness placeholder this test does not substitute: {a}"
                );
                let a = if std::mem::replace(&mut after_i, a == "-I") && Path::new(&a).is_relative()
                {
                    root.join(&a).display().to_string()
                } else if let Some(p) = a.strip_prefix("-I")
                    && !p.is_empty()
                    && Path::new(p).is_relative()
                {
                    format!("-I{}", root.join(p).display())
                } else {
                    a
                };
                if a == MARKS { "-fkiln-written-refs".to_owned() } else { a }
            }));
        }
    }
    out.insert(0, format!("-std={std}"));
    out
}

/// `line` without the field starting at ` <name>` (up to the next space).
fn drop_field(line: &str, name: &str) -> String {
    let mut s = line.to_owned();
    while let Some(i) = s.find(name) {
        let end = s[i + 1..].find(' ').map_or(s.len(), |j| i + 1 + j);
        s.replace_range(i..end, "");
    }
    s
}

/// A marks dump without its marks: the `mark=`, `adl-mark=` and
/// `block-udir` fields, the directive lines and the summary line.
fn without_marks(dump: &str) -> String {
    let mut out = String::with_capacity(dump.len());
    for l in dump.lines() {
        if l.starts_with("using-directive ") || l.starts_with("marks: ") {
            continue;
        }
        let l = drop_field(l, " mark=");
        let l = drop_field(&l, " adl-mark=");
        let l = drop_field(&l, " block-udir");
        out.push_str(&l);
        out.push('\n');
    }
    out
}

/// The `marks:` summary line's numbers: rows, no-context, imported,
/// directives.
fn summary(dump: &str) -> Option<[usize; 4]> {
    let l = dump.lines().find_map(|l| l.strip_prefix("marks: "))?;
    let n: Vec<usize> = l.split(' ').filter_map(|w| w.trim_end_matches(',').parse().ok()).collect();
    n.try_into().ok()
}

/// The number after `<field>#` in `line` (a raw dump's field).
fn raw_field(line: &str, field: &str) -> Option<u32> {
    let rest = &line[line.find(field)? + field.len()..];
    let end = rest.find(|c: char| !c.is_ascii_digit()).unwrap_or(rest.len());
    rest[..end].parse().ok()
}

/// spec/ast.md §18.17.1: a mark admits what its lookup found. Every
/// line of a raw marks dump (`KILN_WREF_RAW`) with a mark `#<m>` and a
/// found declaration `#<d>` has `d <= m`; a mark too early is reported.
fn early_marks(raw_dump: &str) -> Vec<&str> {
    raw_dump
        .lines()
        .filter(|l| {
            let (Some(m), Some(d)) = (raw_field(l, " mark=#"), raw_field(l, " found-decl=#"))
            else {
                return false;
            };
            d > m
        })
        .collect()
}

/// Whether `line` is the row of a using-declaration with `using_if_exists`
/// whose lookup found nothing: `#<n> 14:10-14:17  using-decl  'missing' ->
/// missing@14:1 ... routes=incomplete`. The declaration then makes an entity
/// of its own, at its start and after the mark was taken. No lookup found
/// that entity, so the rule of `early_marks` does not speak of it. Whether
/// such a mark should follow its entity is WP-6764.
fn found_nothing(line: &str) -> bool {
    let position = |s: &str| {
        let (l, c) = s.split_once(':')?;
        Some((l.parse::<u32>().ok()?, c.parse::<u32>().ok()?))
    };
    let start = line.split(' ').nth(1).and_then(|r| position(r.split('-').next()?));
    let found = line.split_once(" -> ").and_then(|(_, r)| {
        let (_, at) = r.split(' ').next()?.rsplit_once('@')?;
        position(at)
    });
    let (Some(start), Some(found)) = (start, found) else { return false };
    line.contains("  using-decl  ")
        && line.contains(" routes=incomplete ")
        && found.0 == start.0
        && found.1 < start.1
}

/// spec/ast.md §18.17.4: the sub-switch changes no line of the dump but
/// its own, on every compiling file of the corpus, every marks dump has
/// its summary, and no mark is before the declaration its lookup found.
#[test]
fn marks_leave_the_corpus_dump_unchanged() {
    let dir = scratch("corpus");
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "cpp"))
        .collect();
    files.sort();
    let mut failures = String::new();
    let mut checked = 0;
    for f in &files {
        let src = std::fs::read_to_string(f).unwrap();
        if src.contains("//@ expect: compile-fail")
            || src.contains("//@ module:")
            || src.contains("//@ pch:")
        {
            continue;
        }
        let name = f.file_stem().unwrap().to_string_lossy().into_owned();
        let path = f.to_string_lossy().into_owned();
        let fl = flags(&src);
        let fl: Vec<&str> = fl.iter().map(String::as_str).collect();
        let dump = ["-fsyntax-only", "-fkiln-dump-written-refs"];
        let off = kiln(&dir, &[&fl[..], &dump, &[&path]].concat());
        let on = kiln(&dir, &[&fl[..], &dump, &[MARKS, &path]].concat());
        if off.code != 0 || on.code != 0 {
            let _ = writeln!(failures, "{name}: exit {} / {}:\n{}", off.code, on.code, on.stderr);
            continue;
        }
        if off.stdout.contains(" mark=") || summary(&off.stdout).is_some() {
            let _ = writeln!(failures, "{name}: marks printed while off");
        }
        if without_marks(&on.stdout) != off.stdout {
            let _ = writeln!(
                failures,
                "{name}: the dump with marks differs\n--- off\n{}--- on\n{}",
                off.stdout, on.stdout
            );
        }
        if summary(&on.stdout).is_none() {
            let _ = writeln!(failures, "{name}: no marks summary:\n{}", on.stdout);
        }
        let raw = kiln_env(&dir, &[&fl[..], &dump, &[MARKS, &path]].concat(), RAW);
        let mut early = early_marks(&raw.stdout);
        early.retain(|l| !found_nothing(l));
        if !early.is_empty() {
            let _ =
                writeln!(failures, "{name}: a mark before what it found:\n{}", early.join("\n"));
        }
        if !raw.stdout.contains(" found-decl=#") && raw.stdout.contains(" mark=#") {
            let _ = writeln!(failures, "{name}: no found-decl fields in the raw dump");
        }
        checked += 1;
    }
    assert!(failures.is_empty(), "{failures}");
    assert!(checked >= 40, "only {checked} corpus files were compared");
}

const MODULE: &str = "export module mk;\nexport namespace mk { inline int one() { return 1; } }\n\
                      export inline int two() { return mk::one() + 1; }\n";
const IMPORTER: &str = "import mk;\nint g() { return mk::one(); }\n";

/// spec/ast.md §18.17.5: rows merged from a module image index the
/// exporting unit's declarations and print `mark=imported`; the
/// importer's own rows have marks. Whether the unit recorded marks does
/// not matter (the image carries none).
#[test]
fn imported_rows_print_imported() {
    let dir = scratch("module");
    std::fs::write(dir.join("mk.cppm"), MODULE).unwrap();
    std::fs::write(dir.join("use.cpp"), IMPORTER).unwrap();
    for (producer, pcm) in [("-fkiln-written-refs", "plain.pcm"), (MARKS, "marks.pcm")] {
        let made = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fkiln-bmi-image",
                "--precompile",
                producer,
                "-x",
                "c++-module",
                "mk.cppm",
                "-o",
                pcm,
            ],
        );
        assert_eq!(made.code, 0, "{}", made.stderr);
        let file = format!("-fmodule-file=mk={pcm}");
        let used = kiln(
            &dir,
            &[
                "-std=c++20",
                "-fsyntax-only",
                "-v",
                "-fkiln-bmi-image",
                "-fkiln-dump-written-refs",
                MARKS,
                &file,
                "use.cpp",
            ],
        );
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(
            used.stderr.contains("imported 'mk' from its declaration image"),
            "{}",
            used.stderr
        );
        let imported: Vec<&str> =
            used.stdout.lines().filter(|l| l.starts_with("mk.cppm:")).collect();
        assert!(!imported.is_empty(), "{}", used.stdout);
        assert!(imported.iter().all(|l| l.contains(" mark=imported")), "{}", used.stdout);
        let own: Vec<&str> = used.stdout.lines().filter(|l| l.starts_with("2:")).collect();
        assert!(!own.is_empty(), "{}", used.stdout);
        assert!(own.iter().all(|l| l.contains(" mark=@")), "{}", used.stdout);
        let rows_with_marks = used.stdout.lines().filter(|l| l.contains(" mark=")).count();
        let [rows, none, imp, _] = summary(&used.stdout).expect("summary");
        assert_eq!((imp, none), (imported.len(), 0), "{}", used.stdout);
        assert_eq!(rows, rows_with_marks, "{}", used.stdout);
    }
}

const HEADER: &str = "namespace n { struct S { int v; }; inline int f(S s) { return s.v; } }\n\
    template <class T> struct X { struct Y { static const int z = 1; };\n\
    template <class U> struct M { static const int k = 3; }; };\n\
    inline int h() { return X<char>::Y::z + X<char>::template M<int>::k; }\n";
const MAIN: &str =
    "int g() { return n::f(n::S{1}) + X<int>::Y::z + X<long>::template M<int>::k; }\n";

/// spec/ast.md §18.17.5: a snapshot made with the table but without
/// marks, restored by a compile that records marks: the prefix's rows are
/// `mark=none` and the main file's have marks. Made with marks, the dump
/// equals the one with the header as an `-include`. Either way no mark
/// is earlier than what its lookup found (a nested-name-specifier name
/// after a template-id or after `template`, in the prefix and in the
/// main file).
#[test]
fn a_prefix_without_marks_has_no_context() {
    let dir = scratch("pch");
    std::fs::write(dir.join("p.h"), HEADER).unwrap();
    std::fs::write(dir.join("m.cpp"), MAIN).unwrap();
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", MARKS];
    let included = kiln(&dir, &[&dump[..], &["-include", "p.h", "m.cpp"]].concat());
    assert_eq!(included.code, 0, "{}", included.stderr);
    for (producer, pch) in [("-fkiln-written-refs", "plain.pch"), (MARKS, "marks.pch")] {
        let made = kiln(&dir, &[producer, "-x", "c++-header", "p.h", "-o", pch]);
        assert_eq!(made.code, 0, "{}", made.stderr);
        let used = kiln(&dir, &[&dump[..], &["-include-pch", pch, "m.cpp"]].concat());
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
        let prefix: Vec<&str> = used.stdout.lines().filter(|l| l.starts_with("p.h:")).collect();
        let own: Vec<&str> = used.stdout.lines().filter(|l| l.starts_with("1:")).collect();
        assert!(!prefix.is_empty() && !own.is_empty(), "{}", used.stdout);
        assert!(own.iter().all(|l| l.contains(" mark=@")), "{}", used.stdout);
        let [_, none, _, _] = summary(&used.stdout).expect("summary");
        let raw = kiln_env(&dir, &[&dump[..], &["-include-pch", pch, "m.cpp"]].concat(), RAW);
        assert_eq!(early_marks(&raw.stdout), Vec::<&str>::new(), "{}", raw.stdout);
        if pch == "plain.pch" {
            assert!(prefix.iter().all(|l| l.contains(" mark=none")), "{}", used.stdout);
            assert_eq!(none, prefix.len(), "{}", used.stdout);
            assert_eq!(without_marks(&used.stdout), without_marks(&included.stdout));
        } else {
            assert_eq!(used.stdout, included.stdout);
        }
    }
    // A compile that records the table without marks prints none.
    let plain = kiln(
        &dir,
        &["-fsyntax-only", "-fkiln-dump-written-refs", "-include-pch", "marks.pch", "m.cpp"],
    );
    assert_eq!(plain.code, 0, "{}", plain.stderr);
    assert!(!plain.stdout.contains("mark="), "{}", plain.stdout);
    assert_eq!(plain.stdout, without_marks(&included.stdout));
}

const SPEC_HEADER: &str = "template <class T> struct X { void f(int pa); struct Y; };\n\
    inline X<long> xl;\n\
    template <> struct X<long>::Y { int yy; int r = yy; };\n\
    inline X<int> xi;\n";
const SPEC_MAIN: &str = "X<int>* m;\n\
    template <> void X<int>::f(int pb) {}\n\
    template <> struct X<int>::Y { int q; };\n";

/// spec/ast.md §18.17.4: a prefix restored without instantiation runs
/// is judged by context. A member its class's instantiation made
/// (`X<int>::Y`, after `xi`) is skipped even when a later explicit
/// specialization redeclares it, and the members of an explicit
/// specialization (`X<long>::Y::r`) are written, so the main file's
/// marks print as they do with the header as an `-include` or from a
/// snapshot with marks (`m`'s is `xi`'s position).
#[test]
fn a_prefix_without_runs_prints_marks_as_with_runs() {
    let dir = scratch("spec");
    std::fs::write(dir.join("s.h"), SPEC_HEADER).unwrap();
    std::fs::write(dir.join("s.cpp"), SPEC_MAIN).unwrap();
    let dump = ["-fsyntax-only", "-fkiln-dump-written-refs", MARKS];
    let own = |out: &str| -> Vec<String> {
        out.lines()
            .filter(|l| l.starts_with(|c: char| c.is_ascii_digit()))
            .map(String::from)
            .collect()
    };
    let included = kiln(&dir, &[&dump[..], &["-include", "s.h", "s.cpp"]].concat());
    assert_eq!(included.code, 0, "{}", included.stderr);
    let want = own(&included.stdout);
    assert!(
        want.iter().any(|l| l.starts_with("1:1-") && l.ends_with(" mark=@s.h:4:15")),
        "{want:?}"
    );
    for (producer, pch) in [("-fkiln-written-refs", "plain.pch"), (MARKS, "marks.pch")] {
        let made = kiln(&dir, &[producer, "-x", "c++-header", "s.h", "-o", pch]);
        assert_eq!(made.code, 0, "{}", made.stderr);
        let used = kiln(&dir, &[&dump[..], &["-include-pch", pch, "s.cpp"]].concat());
        assert_eq!(used.code, 0, "{}", used.stderr);
        assert!(used.stderr.contains("snapshot-timing: restore"), "{}", used.stderr);
        assert_eq!(own(&used.stdout), want, "{pch}");
    }
}
