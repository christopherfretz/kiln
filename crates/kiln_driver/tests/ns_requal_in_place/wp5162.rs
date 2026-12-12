//! Namespace split projection ([namespace.def.general], [namespace.qual]).

use kiln_ast::ns_lookup::NsRef;
use kiln_driver::{
    OpeningWrapSegment, RequalSession, SplitSegmentRefusal, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

use RequalReason as R;
use SplitSide::{Moved, Retained};

type Plan<'p> = &'p [(usize, &'p [(Option<&'p str>, Option<&'p str>, SplitSide)])];

/// A session over the top-level `legacy` openings of `src`, in source
/// order, each described by its segments (boundaries given as the text
/// that starts there); the moved parts form `acme`.
fn session<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    plan: Plan<'_>,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let legacy = fe.ast.symbols().intern("legacy");
    let openings: Vec<_> = fe
        .ast
        .namespace_defs()
        .filter(|n| {
            n.parent == fe.ast.tu && fe.ast.decls.get(n.decl).name().as_ident() == Some(legacy)
        })
        .map(|n| n.decl)
        .collect();
    let at = |needle: Option<&str>| {
        needle
            .map(|n| fe.sm.loc(fe.main_file.unwrap(), u32::try_from(src.find(n).unwrap()).unwrap()))
    };
    let mut edited = Vec::new();
    let mut segments = Vec::new();
    for &(idx, segs) in plan {
        edited.push(openings[idx]);
        for &(start, end, side) in segs {
            let opening = openings[idx];
            segments.push(OpeningWrapSegment { opening, start: at(start), end: at(end), side });
        }
    }
    let acme = fe.ast.symbols().intern("acme");
    RequalSession::with_split_segments(
        fe.ast,
        fe.sm,
        fe.pp.record().unwrap(),
        &edited,
        &segments,
        acme,
        &[],
    )
}

fn cut_at<'p>(cut: &'p str) -> [(Option<&'p str>, Option<&'p str>, SplitSide); 2] {
    [(None, Some(cut), Retained), (Some(cut), None, Moved)]
}

/// The row of role `role` whose name starts where `needle` does.
fn row_at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str, role: RefRole) -> WrittenRefId {
    let offset = u32::try_from(src.find(needle).unwrap()).unwrap();
    let main = fe.main_file.unwrap();
    fe.ast
        .written_refs
        .iter()
        .find(|(_, r)| r.role == role && fe.sm.offset_of(r.range.lo) == Some((main, offset)))
        .map_or_else(|| panic!("no {role:?} row at `{needle}`"), |(id, _)| id)
}

fn names(fe: &FrontEnd<'_, '_>, path: Result<Vec<Symbol>, R>) -> Result<String, R> {
    path.map(|p| {
        p.iter().map(|s| fe.ast.symbols().as_str(*s).to_owned()).collect::<Vec<_>>().join("::")
    })
}

fn as_written(
    fe: &FrontEnd<'_, '_>,
    s: &RequalSession<'_, '_>,
    id: WrittenRefId,
) -> Result<String, R> {
    names(fe, respell_admissible(s, id, 0, NsRef::Real(fe.ast.tu), false))
}

fn rooted(
    fe: &FrontEnd<'_, '_>,
    s: &RequalSession<'_, '_>,
    id: WrittenRefId,
    replaced: u8,
) -> Result<String, R> {
    names(fe, respell_admissible_projected(s, id, replaced, true))
}

fn ok(path: &str) -> Result<String, R> {
    Ok(path.to_owned())
}

/// WP-5162: the braces of the opening come from macros, the cuts are file
/// text between members, and the close and reopen are written in file text
/// from the names of the declarations.
#[test]
fn a_macro_opened_namespace_is_cut_in_file_text() {
    let root = "#define OPEN namespace legacy {
#define CLOSE }
OPEN
int keep = 1;
int move_me = 2;
CLOSE
int u(){ return legacy::keep + legacy::move_me; }
";
    let nested = "#define OPEN namespace legacy::sub {
#define CLOSE }
OPEN
int keep = 1;
int move_me = 2;
int tail(){ return keep + move_me; }
CLOSE
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", root);
        sources.check(compat, |fe| {
            let plan: Plan<'_> = &[(
                0,
                &[
                    (None, Some("int move_me"), Retained),
                    (Some("int move_me"), Some("CLOSE\nint u"), Moved),
                    (Some("CLOSE\nint u"), None, Retained),
                ],
            )];
            let s = session(fe, root, plan)
                .unwrap_or_else(|e| panic!("{:?} {:?}", e.reason, e.opening));
            let keep = row_at(fe, root, "keep + legacy", RefRole::Expr);
            assert_eq!(as_written(fe, &s, keep), ok(""));
            let moved = row_at(fe, root, "move_me; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, moved), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, moved, 1), ok("acme"));
        });
        clang(
            &sources,
            compat,
            "#define OPEN namespace legacy {
#define CLOSE }
OPEN
int keep = 1;
} namespace acme {
int move_me = 2;
} namespace legacy {
CLOSE
int u(){ return legacy::keep + ::acme::move_me; }
int main(){ return u() == 3 ? 0 : 1; }
",
            None,
        );
        let sources = Sources::new("", nested);
        sources.check(compat, |fe| {
            let defs: Vec<_> = fe.ast.namespace_defs().collect();
            let at = |n: &str| {
                let offset = u32::try_from(nested.find(n).unwrap()).unwrap();
                Some(fe.sm.loc(fe.main_file.unwrap(), offset))
            };
            let mut segments = Vec::new();
            for def in &defs {
                let seg =
                    |start, end, side| OpeningWrapSegment { opening: def.decl, start, end, side };
                segments.push(seg(None, at("int move_me"), Retained));
                segments.push(seg(at("int move_me"), at("int tail"), Moved));
                segments.push(seg(at("int tail"), None, Retained));
            }
            let acme = fe.ast.symbols().intern("acme");
            let pp = fe.pp.record().unwrap();
            let root = defs.iter().find(|d| d.component_index == 0).unwrap().decl;
            let s = RequalSession::with_split_segments(
                fe.ast,
                fe.sm,
                pp,
                &[root],
                &segments,
                acme,
                &[],
            )
            .unwrap_or_else(|e| panic!("{:?} {:?}", e.reason, e.opening));
            let keep = row_at(fe, nested, "keep + move_me", RefRole::Expr);
            assert_eq!(as_written(fe, &s, keep), ok(""));
            let moved = row_at(fe, nested, "move_me; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, moved), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, moved, 0), ok("acme::sub"));
        });
        let edited = "#define OPEN namespace legacy::sub {
#define CLOSE }
OPEN
int keep = 1;
} namespace acme::sub {
int move_me = 2;
} namespace legacy::sub {
int tail(){ return keep + ::acme::sub::move_me; }
CLOSE
int main(){ return legacy::sub::tail() == 3 ? 0 : 1; }
";
        clang(&sources, compat, edited, None);
        // One brace closes the nested definition: a reopen with two does
        // not pair with the macro's single `}`.
        clang(
            &sources,
            compat,
            &edited.replace(
                "namespace legacy::sub {\nint tail",
                "namespace legacy { namespace sub {\nint tail",
            ),
            Some("expected '}'"),
        );
    }
}

/// A session that cuts every opening of `src` at `cut`: retained before
/// it, moved after it.
fn cut_all<'a>(
    fe: &'a FrontEnd<'_, '_>,
    src: &str,
    cut: &str,
) -> Result<RequalSession<'a, 'static>, SplitSegmentRefusal> {
    let offset = u32::try_from(src.find(cut).unwrap()).unwrap();
    let at = Some(fe.sm.loc(fe.main_file.unwrap(), offset));
    let defs: Vec<_> = fe.ast.namespace_defs().collect();
    let mut segments = Vec::new();
    for def in &defs {
        let opening = def.decl;
        segments.push(OpeningWrapSegment { opening, start: None, end: at, side: Retained });
        segments.push(OpeningWrapSegment { opening, start: at, end: None, side: Moved });
    }
    let roots: Vec<_> = defs.iter().filter(|d| d.parent == fe.ast.tu).map(|d| d.decl).collect();
    let acme = fe.ast.symbols().intern("acme");
    let pp = fe.pp.record().unwrap();
    RequalSession::with_split_segments(fe.ast, fe.sm, pp, &roots, &segments, acme, &[])
}

/// WP-5162: a cut reads no header text, whichever header token a macro
/// delivers and whatever stands between the header tokens.
#[test]
fn a_cut_reads_no_header_text() {
    // (source, the edited source).
    let cases: &[(&str, &str)] = &[
        (
            "#define OPEN namespace legacy { namespace d {\n#define CLOSE } }\nOPEN\n\
             int keep = 1;\nint move_me = 2;\nCLOSE\n",
            "#define OPEN namespace legacy { namespace d {\n#define CLOSE } }\nOPEN\n\
             int keep = 1;\n} } namespace acme { namespace d {\nint move_me = 2;\nCLOSE\n\
             int main(){ return legacy::d::keep + acme::d::move_me == 3 ? 0 : 1; }\n",
        ),
        (
            "#define NAME legacy\nnamespace NAME {\nint keep = 1;\nint move_me = 2;\n}\n",
            "#define NAME legacy\nnamespace NAME {\nint keep = 1;\n} namespace acme {\n\
             int move_me = 2;\n}\n\
             int main(){ return legacy::keep + acme::move_me == 3 ? 0 : 1; }\n",
        ),
        (
            "#define NS namespace\nNS legacy {\nint keep = 1;\nint move_me = 2;\n}\n",
            "#define NS namespace\nNS legacy {\nint keep = 1;\n} namespace acme {\n\
             int move_me = 2;\n}\n\
             int main(){ return legacy::keep + acme::move_me == 3 ? 0 : 1; }\n",
        ),
        (
            "#define EMPTY\nnamespace legacy EMPTY {\nint keep = 1;\nint move_me = 2;\n}\n",
            "#define EMPTY\nnamespace legacy EMPTY {\nint keep = 1;\n} namespace acme {\n\
             int move_me = 2;\n}\n\
             int main(){ return legacy::keep + acme::move_me == 3 ? 0 : 1; }\n",
        ),
    ];
    for compat in ["19", "22"] {
        for &(src, edited) in cases {
            let sources = Sources::new("", src);
            sources.check(compat, |fe| {
                cut_all(fe, src, "int move_me").unwrap_or_else(|e| panic!("{src}: {:?}", e.reason));
            });
            clang(&sources, compat, edited, None);
        }
        // A boundary before the end of the invocation that opens the
        // namespace is not in its body.
        let src = "#define OPEN namespace legacy {\n#define CLOSE }\nOPEN\nint keep;\nCLOSE\n";
        Sources::new("", src).check(compat, |fe| {
            let refusal = cut_all(fe, src, "OPEN\nint keep").err().unwrap();
            assert!(refusal.opening.is_some());
        });
    }
}

/// WP-5162: what a cut refuses does not depend on where the header is
/// written.
#[test]
fn a_macro_opened_namespace_refuses_a_cut_as_file_text_does() {
    let cut: Plan<'_> = &[(0, &cut_at("int move_me"))];
    let cases: &[(&str, R)] = &[
        (
            "#define OPEN namespace legacy { inline namespace v1 {\n#define CLOSE } }\nOPEN\n\
             int keep;\nint move_me;\nCLOSE\n",
            R::UnsupportedForm,
        ),
        (
            "namespace legacy { inline namespace v1 {\nint keep;\nint move_me;\n} }\n",
            R::UnsupportedForm,
        ),
        (
            "#define OPEN namespace [[deprecated]] legacy {\n#define CLOSE }\nOPEN\nint keep;\n\
             int move_me;\nCLOSE\n",
            R::UnsupportedForm,
        ),
        ("namespace [[deprecated]] legacy {\nint keep;\nint move_me;\n}\n", R::UnsupportedForm),
        // One invocation delivers both braces: no cut is file text.
        (
            "#define IN(...) namespace legacy { __VA_ARGS__ }\nIN(int keep; int move_me;)\n",
            R::InsideMacroInvocation,
        ),
    ];
    let with_members = "#define OPEN namespace legacy { int first = 1;\n\
                        #define CLOSE int last = 8; }\nOPEN\nint keep = 2;\nint move_me = 4;\n\
                        CLOSE\nint u(){ return legacy::first + legacy::last; }\n";
    for compat in ["19", "22"] {
        for &(src, reason) in cases {
            Sources::new("", src).check(compat, |fe| {
                let refusal = session(fe, src, cut).err().unwrap_or_else(|| panic!("{src}"));
                assert_eq!(refusal.reason, reason, "{src}");
                assert!(refusal.opening.is_some());
            });
        }
        // Members the macros deliver are placed by their invocations.
        let sources = Sources::new("", with_members);
        sources.check(compat, |fe| {
            let s = session(fe, with_members, cut).unwrap_or_else(|e| panic!("{:?}", e.reason));
            let first = row_at(fe, with_members, "first + legacy", RefRole::Expr);
            assert_eq!(as_written(fe, &s, first), ok(""));
            let last = row_at(fe, with_members, "last; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, last), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, last, 1), ok("acme"));
        });
        clang(
            &sources,
            compat,
            "#define OPEN namespace legacy { int first = 1;\n#define CLOSE int last = 8; }\n\
             OPEN\nint keep = 2;\n} namespace acme {\nint move_me = 4;\nCLOSE\n\
             int u(){ return legacy::first + ::acme::last; }\n\
             int main(){ return u() == 9 ? 0 : 1; }\n",
            None,
        );
        // Reopened without `inline`, the moved part is no longer a member
        // of the enclosing namespace: why an inline chain refuses.
        clang(
            &sources,
            compat,
            "#define OPEN namespace legacy { inline namespace v1 {\n#define CLOSE } }\nOPEN\n\
             int keep = 1;\n} } namespace acme { namespace v1 {\nint move_me = 2;\nCLOSE\n\
             int main(){ return acme::move_me; }\n",
            Some("no member named 'move_me' in namespace 'acme'"),
        );
    }
}
