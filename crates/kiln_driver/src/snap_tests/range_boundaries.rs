//! The cross-file macro index is filled only on request (spec/ast.md
//! §19.10, WP-5627): what a late request answers after
//! a precompiled header, a module or header-unit import, a requalification
//! session and an exact-path re-run, and that an ordinary compile never makes one.

use std::path::{Path, PathBuf};

use kiln_ast::Ast;
use kiln_ast::decl_extents::FileRangeError;
use kiln_ast::ids::DeclId;
use kiln_source::{ExpansionKind, Loc, SourceManager};

use super::{PP_OBSERVER, PpCheck};
use crate::exact_path::{
    ExactPathConfig, ExactPathEdit, FileEdit, TextReplacement, run_exact_path,
};
use crate::front_end::{FrontEndOptions, run_front_end};
use crate::pch_snapshot::Capture;

const LEVELS: [&str; 2] = ["-fclang-compat=19", "-fclang-compat=22"];

/// `F(` left open at the end of a header.
const OPEN_H: &str = "F(\n";
/// Same-file macros, an interior `#include`, a cross-file macro, and a
/// partial specialization, which asks for inclusions in every compile.
const PREFIX_H: &str = "\
#define F(x) x
#define EMPTY
int pre_ok = F(1);
int pre_cross =
#include \"open.h\"
2);
struct pre_inc {
#include \"empty.h\"
int m; };
template <class T, class U> struct P {};
template <class T> struct P<T, F(int)> {};
";
const MAIN_CPP: &str = "\
int own_ok = F(3) + F(F(4));
int own_cross = F(5) +
#include \"open.h\"
6) + pre_cross;
template <class T> struct P<T, F(long)> {};
P<int, long> own_use;
";

struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str, files: &[(&str, &str)]) -> Self {
        let d = std::env::temp_dir().join(format!("kiln-snap-wp5627-{tag}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        for (name, text) in [("open.h", OPEN_H), ("empty.h", "\n")].iter().chain(files) {
            std::fs::write(d.join(name), text).unwrap();
        }
        Self(d)
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_str().unwrap().to_owned()
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Runs the driver and hands the finished unit to `check`, which must run
/// if there is one. Returns standard error.
fn kiln(args: &[&str], check: Option<PpCheck>) -> String {
    let command_line: Vec<String> = ["-std=c++20", "--target=aarch64-unknown-linux-gnu"]
        .iter()
        .chain(args)
        .map(|&a| a.to_owned())
        .collect();
    PP_OBSERVER.with(|o| *o.borrow_mut() = check);
    let capture = Capture::default();
    let io = crate::Io {
        stdout: Box::new(std::io::sink()),
        stderr: crate::SharedWriter::new(capture.clone()),
        stdin: Box::new(std::io::empty()),
    };
    let status = crate::run_as("kiln++", &command_line, io);
    let stderr = capture.text();
    assert_eq!(status, 0, "{command_line:?}\n{stderr}");
    PP_OBSERVER.with(|o| assert!(o.borrow().is_none(), "the unit was not observed"));
    stderr
}

/// How many expansion entries the cross-file macro index covers.
fn scanned(sm: &SourceManager) -> u32 {
    let text = format!("{sm:?}");
    let (_, rest) = text.split_once("cross_macros_scanned: ").expect("the counter");
    rest.split(|c: char| !c.is_ascii_digit()).next().unwrap().parse().unwrap()
}

/// The file location of the end of the outermost invocation at `loc`.
fn end_loc(sm: &SourceManager, mut loc: Loc) -> Loc {
    while loc.is_macro() {
        loc = sm.expansion_info(loc).expect("an entry").expansion.hi;
    }
    loc
}

/// The endpoints an index filled after every expansion holds, computed
/// here from the public list of expansion entries.
fn eager(sm: &SourceManager) -> (Vec<Loc>, Vec<Loc>) {
    let (mut starts, mut ends) = (Vec::new(), Vec::new());
    for e in sm.expansion_entries(0) {
        let ExpansionKind::Macro { name } = e.info.kind else { continue };
        let lo = sm.expansion_loc(e.info.expansion.lo);
        let hi = end_loc(sm, e.info.expansion.hi);
        let name = sm.expansion_loc(name.lo);
        let apart = |from: Loc| sm.same_entry_distance(from, hi).is_none();
        if apart(lo) || (name != lo && apart(name)) {
            starts.extend([name, lo].into_iter().filter(|l| l.is_file()));
            ends.extend(Some(hi).filter(|l| l.is_file()));
        }
    }
    starts.sort_unstable();
    starts.dedup();
    (starts, ends)
}

/// Compares the lazily filled index with [`eager`] around every endpoint of
/// every macro invocation. Returns the number of cross-file starts.
fn agree(label: &str, sm: &SourceManager) -> usize {
    let (starts, ends) = eager(sm);
    let mut points: Vec<Loc> = Vec::new();
    for e in sm.expansion_entries(0) {
        for at in [sm.expansion_loc(e.info.expansion.lo), end_loc(sm, e.info.expansion.hi)] {
            if let Some((first, last)) = sm.entry_bounds(at).filter(|_| at.is_file()) {
                points.extend([first, at, at.with_offset(1).min(last), last]);
            }
        }
    }
    points.sort_unstable();
    points.dedup();
    assert!(points.len() < 500, "{label}: every pair of {} points", points.len());
    for &lo in &points {
        for &hi in points.iter().filter(|&&hi| hi > lo) {
            let want = starts.iter().any(|&s| lo <= s && s < hi)
                || ends.iter().any(|&e| lo < e && e <= hi);
            assert_eq!(sm.has_cross_file_macro_in(lo, hi), want, "{label}: {lo:?}..{hi:?}");
        }
    }
    assert_eq!(scanned(sm), sm.expansion_count(), "{label}");
    starts.len()
}

fn find(label: &str, ast: &Ast, name: &str) -> DeclId {
    ast.decls
        .ids()
        .find(|&d| {
            let n = ast.decls.get(d).name().as_ident();
            n.is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .unwrap_or_else(|| panic!("{label}: no '{name}'"))
}

/// The file ranges of the declarations of [`PREFIX_H`] and [`MAIN_CPP`].
fn check_ranges(label: &str, ast: &Ast, sm: &SourceManager) {
    let range = |name| {
        let r = ast.decl_file_range(find(label, ast, name), sm);
        r.map(|r| r.text(sm).unwrap_or("?").to_owned())
    };
    assert_eq!(range("pre_cross"), Err(FileRangeError::MacroSpansFiles), "{label}");
    assert_eq!(range("own_cross"), Err(FileRangeError::MacroSpansFiles), "{label}");
    assert_eq!(range("pre_inc"), Err(FileRangeError::SpansFiles), "{label}");
    assert!(range("pre_ok").is_ok_and(|t| t.ends_with("int pre_ok = F(1);")), "{label}");
    assert_eq!(range("own_ok").as_deref(), Ok("int own_ok = F(3) + F(F(4));"), "{label}");
}

/// The first request of the unit, made at its end: nothing was indexed
/// before it, and the answers are the eager ones.
fn late(label: &'static str, prefix: bool, cross: usize) -> PpCheck {
    Box::new(move |ast, sm, _| {
        assert!(sm.expansion_count() > 0, "{label}");
        assert_eq!(scanned(sm), 0, "{label}: indexed before the first request");
        let pre = ast.decl_extent(find(label, ast, "pre_cross")).expect("an extent").full.lo;
        assert_eq!(sm.is_snapshot_prefix_loc(pre), prefix, "{label}");
        check_ranges(label, ast, sm);
        assert_eq!(agree(label, sm), cross, "{label}: cross-file macros");
    })
}

/// A unit with cross-file macros that asks for inclusions and not for
/// extents fills nothing.
#[test]
fn an_ordinary_compile_indexes_no_cross_file_macros() {
    let main = format!("#include \"prefix.h\"\n{MAIN_CPP}");
    let t = Tree::new("plain", &[("prefix.h", PREFIX_H), ("main.cpp", &main)]);
    for level in LEVELS {
        for extents in [None, Some("-fkiln-decl-extents")] {
            let check: PpCheck = Box::new(|_, sm, _| {
                assert!(!eager(sm).0.is_empty());
                assert_eq!(scanned(sm), 0);
            });
            let main = t.path("main.cpp");
            let mut args = vec![level, "-fsyntax-only", &main];
            args.extend(extents);
            kiln(&args, Some(check));
        }
    }
}

#[test]
fn late_requests_after_a_pch_load_and_a_pch_replay() {
    let t = Tree::new("pch", &[("prefix.h", PREFIX_H), ("main.cpp", MAIN_CPP)]);
    let (header, pch, main) = (t.path("prefix.h"), t.path("prefix.pch"), t.path("main.cpp"));
    for level in LEVELS {
        let common = [level, "-v", "-fkiln-decl-extents"];
        let run = |extra: &[&str], check| kiln(&[&common[..], extra].concat(), check);
        let log = run(&["-x", "c++-header", &header, "-o", &pch], None);
        assert!(log.contains("snapshot written"), "{log}");
        let use_pch = ["-fsyntax-only", "-include-pch", &pch, &main];
        run(&use_pch, Some(late("pch load", true, 2)));
        let replay = [&["-fno-kiln-pch-snapshot"], &use_pch[..]].concat();
        run(&replay, Some(late("pch replay", false, 2)));
        let textual = ["-fsyntax-only", "-include", &header, &main];
        run(&textual, Some(late("textual", false, 2)));
    }
}

#[test]
fn late_requests_after_a_module_import() {
    let module = format!("export module m;\nexport extern \"C++\" {{\n{PREFIX_H}}}\n");
    let main = format!("import m;\n#define F(x) x\n{MAIN_CPP}");
    let t = Tree::new("module", &[("m.cppm", &module), ("main.cpp", &main)]);
    let (unit, pcm, main) = (t.path("m.cppm"), t.path("m.pcm"), t.path("main.cpp"));
    let import = format!("-fmodule-file=m={pcm}");
    for level in LEVELS {
        let common = [level, "-v", "-fkiln-decl-extents"];
        let run = |extra: &[&str], check| kiln(&[&common[..], extra].concat(), check);
        let log = run(&["-fkiln-bmi-image", "--precompile", &unit, "-o", &pcm], None);
        assert!(log.contains("with a declaration image of "), "{log}");
        run(&["-fsyntax-only", &import, &main], Some(late("module replay", false, 2)));
        // The image stores the exporting unit's verdicts, and of its
        // expansions those a carried location names, `pre_cross`'s included.
        let image = ["-fkiln-bmi-image", "-fsyntax-only", &import, &main];
        let log = run(&image, Some(late("module image", false, 2)));
        assert!(log.contains("imported 'm' from its declaration image"), "{log}");
    }
}

/// A header unit's module file carries no declaration image, so its import
/// is always a replay. The importer gets the header's macros from it, too.
#[test]
fn late_requests_after_a_header_unit_import() {
    let header = PREFIX_H.replace("int pre_", "inline int pre_");
    let main = format!("import \"prefix.h\";\n{MAIN_CPP}");
    let t = Tree::new("header-unit", &[("prefix.h", &header), ("main.cpp", &main)]);
    let (unit, pcm, main) = (t.path("prefix.h"), t.path("prefix.pcm"), t.path("main.cpp"));
    let import = format!("-fmodule-file={pcm}");
    for level in LEVELS {
        let common = [level, "-v", "-fkiln-decl-extents", "-fkiln-bmi-image"];
        let run = |extra: &[&str], check| kiln(&[&common[..], extra].concat(), check);
        let log = run(&["-fmodule-header=user", &unit, "-o", &pcm], None);
        assert!(log.contains("(no declaration image: "), "{log}");
        run(&["-fsyntax-only", &import, &main], Some(late("header unit", false, 2)));
    }
}

/// A session holds the unit's manager; the requests come after its queries.
#[test]
fn late_requests_in_a_requal_session() {
    let main = format!("#include \"prefix.h\"\n{MAIN_CPP}namespace n {{ P<int, int> q; }}\n");
    let t = Tree::new("requal", &[("prefix.h", PREFIX_H), ("main.cpp", &main)]);
    for level in LEVELS {
        let check: PpCheck = Box::new(|ast, sm, pp| {
            let cf = kiln_ast::ns_lookup::NsCounterfactual::NONE;
            let session = crate::RequalSession::new(ast, sm, pp.expect("a record"), &cf);
            let rows: Vec<_> = ast.written_refs.iter().map(|(id, _)| id).collect();
            assert!(!rows.is_empty());
            let owners = || rows.iter().map(|&r| session.projected_ref_owner(r)).collect();
            let before: Vec<_> = owners();
            assert!(before.iter().any(Result::is_ok), "{before:?}");
            assert_eq!(scanned(sm), 0, "the session indexed cross-file macros");
            check_ranges("requal", ast, sm);
            assert_eq!(agree("requal", sm), 2);
            assert_eq!(before, owners(), "the session's answers after the requests");
        });
        let main = t.path("main.cpp");
        let tables = ["-fkiln-decl-extents", "-fkiln-written-refs", "-fkiln-pp-record"];
        kiln(&[&[level, "-fsyntax-only"], &tables[..], &[&main]].concat(), Some(check));
    }
}

/// Both units of an exact-path re-run: `P`, asked by the re-run itself, and
/// `P'`, whose cross-file macros an edit before them has moved.
#[test]
fn late_requests_in_an_exact_path_rerun() {
    let main = format!("#include \"prefix.h\"\nint first = 1;\n{MAIN_CPP}");
    let t = Tree::new("exact", &[("prefix.h", PREFIX_H), ("main.cpp", &main)]);
    let options = || FrontEndOptions {
        decl_extents: true,
        record_lookups: true,
        ..FrontEndOptions::default()
    };
    for level in LEVELS {
        let args: Vec<String> =
            [level, "-std=c++20", "-fsyntax-only", &t.path("main.cpp")].map(str::to_owned).to_vec();
        let r = run_front_end("kiln++", &args, options(), |p| {
            assert_eq!(scanned(p.sm), 0, "P");
            let config = ExactPathConfig::from_front_end(p);
            let first = p.ast.decl_file_range(find("P", p.ast, "first"), p.sm).unwrap();
            let text = "int first = F(7) + F(F(8));";
            let edit = ExactPathEdit {
                file_edits: vec![FileEdit {
                    path: Path::new(&t.path("main.cpp")).to_path_buf(),
                    replacements: vec![TextReplacement::new(first.start, first.end, text)],
                }],
                ..ExactPathEdit::default()
            };
            let rerun =
                run_exact_path(p.ast, p.sm, &config, "kiln++", &args, options(), &edit, |u| {
                    let fe = u.front_end;
                    check_ranges("P'", fe.ast, fe.sm);
                    let first = fe.ast.decl_file_range(find("P'", fe.ast, "first"), fe.sm);
                    assert_eq!(first.unwrap().text(fe.sm), Some(text));
                    assert_eq!(agree("P'", fe.sm), 2);
                });
            assert_eq!(rerun.expect("a re-run").report.value, Some(()));
            check_ranges("P", p.ast, p.sm);
            assert_eq!(agree("P", p.sm), 2);
        })
        .unwrap();
        assert_eq!((r.value, r.errors), (Some(()), 0), "{:?}", r.first_error);
    }
}
