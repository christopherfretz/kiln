//! Written ranges after a line splice, from the rows of a unit (spec/pp.md
//! "Written ranges", W1; [lex.phases]/2). A row's range starts at the
//! splice, as its token's span does; `PpRecord::written_range` of it starts
//! at the name. The respelling queries answer as they did.
#![forbid(unsafe_code)]

mod scratch;

use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::{QualLink, RefRole};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    NameGap, RequalReason, RequalSession, placement_certificate, respell_admissible,
};
use kiln_pp::{Place, Written};

const DECLS: &str = "\
namespace old_root { namespace app { namespace trace {
struct Sink { static Sink& the() { static Sink s; return s; }
  bool live() const { return true; } int out() const { return 0; } };
int depth();
} } }
";

/// Runs `check` on a unit that includes `header` as `t.h` and calls `f`.
fn unit(header: &str, flags: &[&str], check: impl FnOnce(&FrontEnd<'_, '_>) + Send) {
    let dir = scratch::scratch("written-range-splices");
    std::fs::write(dir.join("t.h"), header).unwrap();
    let main = dir.join("t.cpp");
    std::fs::write(&main, "#include \"t.h\"\nint g() { return f(); }\n").unwrap();
    let mut args = vec!["-std=c++20".to_owned(), "-fsyntax-only".to_owned()];
    args.extend(flags.iter().map(|&f| f.to_owned()));
    args.push(main.to_str().unwrap().to_owned());
    let mut options = FrontEndOptions::default();
    options.written_refs = true;
    options.decl_extents = true;
    options.pp_record = true;
    let report = run_front_end("kiln++", &args, options, check).unwrap();
    assert_eq!(report.errors, 0, "{:?}\n{header}", report.first_error);
}

/// The rows spelled `name` in the header, in order: each one's own start
/// offset and its written range.
fn rows(fe: &FrontEnd<'_, '_>, name: &str) -> Vec<(u32, Written)> {
    let pp = fe.pp.record().unwrap();
    let mut rows = Vec::new();
    for (_, row) in fe.ast.written_refs.iter() {
        let (_, start) = fe.sm.offset_of(fe.sm.spelling_loc(row.range.lo)).unwrap();
        let written = pp.written_range(fe.sm, row.range).unwrap();
        let text = &fe.sm.text(written.file)[written.lo as usize..written.hi as usize];
        if text == name {
            rows.push((start, written));
        }
    }
    rows.sort_unstable_by_key(|r| r.0);
    rows.dedup();
    rows
}

/// A macro with a name at the start of a continued line, for each splice.
/// Both uses of `old_root` have a range of eight bytes that are the name.
#[test]
fn a_name_on_a_continued_line_of_a_macro() {
    let plain: &[&str] = &[];
    for (splice, colons, flags) in [
        ("\\\n", "", plain),
        ("\\\n\\\n", "", plain),
        ("\\\r\n", "", plain),
        ("\\ \n", "", plain),
        ("\\\n", "::", plain),
        ("??/\n", "", &["-trigraphs"]),
    ] {
        let header = format!(
            "{DECLS}#define TRACE_OUT \\\n\
             if (old_root::app::trace::Sink::the().live()) {splice}\
             {colons}old_root::app::trace::Sink::the().out()\n\
             int f() {{ TRACE_OUT; return 0; }}\n"
        );
        let after_if = header.find("(old_root").unwrap() + 1;
        let continued = header.rfind("old_root").unwrap();
        unit(&header, flags, |fe| {
            let found = rows(fe, "old_root");
            let ranges: Vec<_> = found.iter().map(|(_, w)| (w.lo as usize, w.hi - w.lo)).collect();
            assert_eq!(ranges, [(after_if, 8), (continued, 8)], "{splice:?}");
            assert!(found.iter().all(|(_, w)| matches!(w.place, Place::Body { .. })));
            // The row itself is as before: a key in token locations.
            let before = if colons.is_empty() { splice.len() } else { 0 };
            assert_eq!(found[1].0 as usize, continued - before, "{splice:?}");
        });
    }
}

/// The gap between the written ranges of two components holds the splice.
#[test]
fn the_gap_between_two_written_ranges_holds_the_splice() {
    for (splice, gap) in [("", NameGap::WhiteSpace), ("\\\n", NameGap::Splice)] {
        let name = format!("old_root::{splice}app::trace::depth");
        for header in [
            format!("{DECLS}int f() {{ return {name}(); }}\n"),
            format!("{DECLS}#define ID(x) x\nint f() {{ return ID({name}()); }}\n"),
            format!("{DECLS}#define DEPTH {name}()\nint f() {{ return DEPTH; }}\n"),
        ] {
            unit(&header, &[], |fe| {
                let parts = ["old_root", "app", "trace", "depth"];
                let written = parts.map(|part| rows(fe, part).last().unwrap().1);
                let ranges = written.map(|w| (w.lo, w.hi));
                let file = written[0].file;
                let between = ranges[0].1 as usize..ranges[1].0 as usize;
                assert_eq!(fe.sm.text(file)[between], format!("::{splice}"));
                let extent = (ranges[0].0, ranges[3].1);
                let gaps = fe.qualified_name_gaps(file, extent, &ranges, false).unwrap();
                let kinds: Vec<_> = gaps.iter().map(|g| g.kind).collect();
                assert_eq!(kinds, [gap, NameGap::WhiteSpace, NameGap::WhiteSpace], "{header}");
            });
        }
    }
}

/// The answers for replacing `old_root` of the call in `f`, unrooted and
/// rooted, with the certificate's site as text.
fn respell(header: &str, flags: &[&str]) -> [Result<Option<String>, RequalReason>; 2] {
    let mut answers = [Err(RequalReason::NoEvidence), Err(RequalReason::NoEvidence)];
    let out = &mut answers;
    unit(header, flags, |fe| {
        let (ast, pp) = (fe.ast, fe.pp.record().unwrap());
        let root = ast.namespace_defs().next().unwrap().decl;
        let target = NsRef::Real(ast.primary_context(root));
        // `f` has the one expression whose name has a qualifier.
        let mut rows = ast.written_refs.iter();
        let (row, _) = rows
            .find(|(_, r)| r.role == RefRole::Expr && r.qualifier.link() != QualLink::None)
            .unwrap();
        let session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
        for (rooted, answer) in [false, true].into_iter().zip(out) {
            let respelled = respell_admissible(&session, row, 1, target, rooted);
            let certificate = placement_certificate(&session, row, 1, target, rooted);
            *answer = respelled.map(|_| {
                let site = certificate.ok()?.site;
                Some(fe.sm.text(site.file)[site.lo as usize..site.hi as usize].to_owned())
            });
        }
    });
    answers
}

/// A certificate reads the bytes from the token's own location. A splice
/// directly before the name is refused by name there, as in file text, and
/// one before the token in front of the name changes nothing.
#[test]
fn a_splice_before_a_name_is_trivia_for_a_respelling() {
    let name = "old_root::app::trace::depth()";
    let programs = |text: &str| {
        [
            format!("{DECLS}int f() {{ return 1 {text}; }}\n"),
            format!("{DECLS}#define ID(x) x\nint f() {{ return ID(1 {text}); }}\n"),
            format!("{DECLS}#define DEPTH 1 {text}\nint f() {{ return DEPTH; }}\n"),
        ]
    };
    let sites = [None, Some("old_root::app".to_owned()), Some("old_root::app".to_owned())];
    for before in ["+ ", "\\\n+ "] {
        for (header, site) in programs(&format!("{before}{name}")).iter().zip(&sites) {
            assert_eq!(respell(header, &[]), [Ok(site.clone()), Ok(site.clone())], "{header}");
        }
    }
    let refused = [Err(RequalReason::TriviaInExtent), Err(RequalReason::TriviaInExtent)];
    for (splice, flags) in [("\\\n", &[][..]), ("\\\r\n", &[]), ("??/\n", &["-trigraphs"])] {
        for header in programs(&format!("+ {splice}{name}")) {
            assert_eq!(respell(&header, flags), refused, "{header}");
        }
    }
}

/// The name of a namespace opening that a macro writes: a rename of it is
/// certified without a splice before the name, and refused with one.
#[test]
fn a_splice_before_the_name_of_an_opening_is_refused() {
    for (splice, refusal) in [("", None), ("\\\n", Some(RequalReason::UnsupportedForm))] {
        for open in [
            format!("#define OPEN namespace {splice}lib {{\nOPEN"),
            format!("#define ID(x) x\nID(namespace {splice}lib {{)"),
        ] {
            let header = format!("{open} int v; }}\nint f() {{ return 0; }}\n");
            unit(&header, &[], |fe| {
                let root = fe.ast.namespace_defs().next().unwrap().decl;
                let renamed = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    fe.ast.symbols().intern("other"),
                    &[],
                );
                assert_eq!(renamed.err(), refusal, "{header}");
            });
        }
    }
}

/// Ask about the qualifier's first component. The pasted name itself
/// need not have a written range.
fn check_macro_prefix(header: &str, replaced: u8) {
    unit(header, &[], |fe| {
        let (ast, pp) = (fe.ast, fe.pp.record().unwrap());
        let root = ast.namespace_defs().next().unwrap().decl;
        let target = NsRef::Real(ast.primary_context(root));
        let (row, _) = ast
            .written_refs
            .iter()
            .find(|(_, r)| {
                r.role == RefRole::Nns
                    && pp.written_range(fe.sm, r.range).is_ok_and(|w| {
                        &fe.sm.text(w.file)[w.lo as usize..w.hi as usize] == "old_root"
                    })
            })
            .unwrap();
        let session = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
        for rooted in [false, true] {
            let refusal = Some(RequalReason::TriviaInExtent);
            assert_eq!(respell_admissible(&session, row, replaced, target, rooted).err(), refusal);
            assert_eq!(
                placement_certificate(&session, row, replaced, target, rooted)
                    .and_then(|c| c.admissible())
                    .err(),
                refusal
            );
        }
    });
}

#[test]
fn a_spliced_prefix_before_a_paste_is_trivia() {
    check_macro_prefix(
        &format!(
            "{DECLS}#define CALL(name) return \\\nold_root::app::trace::dep##name()\n\
                  int f() {{ CALL(th); }}\n"
        ),
        3,
    );
}

#[test]
fn a_splice_before_the_operator_in_a_macro_is_trivia() {
    check_macro_prefix(
        "namespace old_root { namespace app { namespace trace { struct V {}; int operator+(V, V); } } }\n\
         #define U using old_root::app::trace::\\\noperator+;\n\
         int f() { U return 0; }\n",
        0,
    );
}

/// Certify a replacement-list token independently of the opening used
/// to construct the session. The splice makes the bytes inexact.
#[test]
fn a_spliced_header_site_is_not_an_exact_name() {
    for (splice, expected) in [("", Ok(0)), ("\\\n", Err(RequalReason::UnsupportedForm))] {
        let header =
            format!("#define NAME {splice}lib\nnamespace lib {{}}\nint f() {{ return 0; }}\n");
        unit(&header, &[], |fe| {
            let root = fe.ast.namespace_defs().next().unwrap().decl;
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[root],
                fe.ast.symbols().intern("other"),
                &[],
            )
            .unwrap();
            let (file, _) = fe.sm.offset_of(fe.ast.decls.get(root).loc()).unwrap();
            let at = fe.sm.loc(file, u32::try_from("#define NAME ".len()).unwrap());
            assert_eq!(session.header_site(at), expected);
        });
    }
}
