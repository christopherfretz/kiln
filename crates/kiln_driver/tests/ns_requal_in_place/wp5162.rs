//! Namespace split projection ([namespace.def.general], [namespace.qual]).

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsRef, split_decl_file_spans};
use kiln_driver::{
    OpeningWrapSegment, RequalSession, SplitRedeclaration, SplitRedeclarations,
    SplitSegmentRefusal, SplitSide, respell_admissible, respell_admissible_projected,
};
use kiln_source::Span;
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

fn cut_at(cut: &str) -> [(Option<&str>, Option<&str>, SplitSide); 2] {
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
            assert_eq!(as_written(fe, &s, keep), Ok(String::new()));
            let moved = row_at(fe, root, "move_me; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, moved), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, moved, 1), Ok("acme".to_owned()));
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
    }
}

#[test]
fn a_macro_opened_nested_definition_reopens_its_shared_brace() {
    let nested = "#define OPEN namespace legacy::sub {
#define CLOSE }
OPEN
int keep = 1;
int move_me = 2;
int tail(){ return keep + move_me; }
CLOSE
";
    for compat in ["19", "22"] {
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
            assert_eq!(as_written(fe, &s, keep), Ok(String::new()));
            let moved = row_at(fe, nested, "move_me; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, moved), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, moved, 0), Ok("acme::sub".to_owned()));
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
                let session = cut_all(fe, src, "int move_me")
                    .unwrap_or_else(|e| panic!("{src}: {:?}", e.reason));
                let offset = u32::try_from(src.find("int move_me").unwrap()).unwrap();
                let at = fe.sm.loc(fe.main_file.unwrap(), offset);
                let chain = session.split_reopen_chain(at).unwrap();
                assert!(
                    chain.groups.iter().all(|group| {
                        group.opener_macro.is_none() && group.closer_macro.is_none()
                    })
                );
                let rendered = chain.render(fe.ast.symbols());
                let body = src.replacen("int move_me", &format!("{rendered}\nint move_me"), 1);
                let (_, main_body) = edited.split_once("int main()").unwrap();
                clang(&sources, compat, &format!("{body}\nint main(){main_body}"), None);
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

/// [namespace.def.general], [cpp.replace]: an empty header macro is
/// harmless when a directly written root is renamed before a retained cut.
#[test]
fn a_retained_cut_can_follow_a_renamed_header_with_an_empty_macro() {
    let src = "#define EMPTY_VIS
namespace EMPTY_VIS legacy {
    int moved = 7;
    int stays = 5;
}
";
    let cut = "int stays";
    let plan: Plan<'_> = &[(0, &[(None, Some(cut), Moved), (Some(cut), None, Retained)])];
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let split = session(fe, src, plan).unwrap();
            let offset = u32::try_from(src.find(cut).unwrap()).unwrap();
            let at = fe.sm.loc(fe.main_file.unwrap(), offset);
            let chain = split.split_reopen_chain(at).unwrap().render(fe.ast.symbols());
            let edited = src.replace("EMPTY_VIS legacy", "EMPTY_VIS acme").replacen(
                cut,
                &format!("{chain}\n{cut}"),
                1,
            );
            let tested = format!(
                "{edited}\nint main() {{ return acme::moved + legacy::stays == 12 ? 0 : 1; }}"
            );
            clang(&sources, compat, &tested, None);
        });
    }
}

/// WP-5162: an ordinary macro-spelled header can be reopened from its
/// declared namespace names. Inline or attributed macro headers also
/// require the evidence used to preserve those properties (WP-5178).
#[test]
fn a_macro_opened_namespace_checks_properties_and_member_positions() {
    let cut: Plan<'_> = &[(0, &cut_at("int move_me"))];
    let cases: &[(&str, R)] = &[
        (
            "#define OPEN namespace legacy { inline namespace v1 {\n#define CLOSE } }\nOPEN\n\
             int keep;\nint move_me;\nCLOSE\n",
            R::UnsupportedForm,
        ),
        (
            "#define OPEN namespace [[deprecated]] legacy {\n#define CLOSE }\nOPEN\nint keep;\n\
             int move_me;\nCLOSE\n",
            R::UnsupportedForm,
        ),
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
        for (src, reason) in cases {
            Sources::new("", src).check(compat, |fe| {
                let refusal = session(fe, src, cut).err().unwrap_or_else(|| panic!("{src}"));
                assert_eq!(&refusal.reason, reason, "{src}");
                assert!(refusal.opening.is_some());
            });
        }
        // Members the macros deliver are placed by their invocations.
        let sources = Sources::new("", with_members);
        sources.check(compat, |fe| {
            let s = session(fe, with_members, cut).unwrap_or_else(|e| panic!("{:?}", e.reason));
            let first = row_at(fe, with_members, "first + legacy", RefRole::Expr);
            assert_eq!(as_written(fe, &s, first), Ok(String::new()));
            let last = row_at(fe, with_members, "last; }", RefRole::Expr);
            assert_eq!(as_written(fe, &s, last), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, last, 1), Ok("acme".to_owned()));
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
const REPRO: &str = "namespace legacy {
template<class T> struct R { static int h; int f(); struct I { static int k; }; enum E { e0 }; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
template<class T> int R<T>::f(){return h;}
template<class T> int R<T>::I::k=0;
int m(){ R<int> r; return g(r)+R<int>::h+r.f()+R<int>::I::k+R<int>::e0; }
}
template struct legacy::R<char>;
int u(){ return legacy::R<long>::h + legacy::m(); }
";

const REPRO_EDITED: &str = "namespace legacy {
template<class T> struct R { static int h; int f(); struct I { static int k; }; enum E { e0 }; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
template<class T> int R<T>::f(){return h;}
template<class T> int R<T>::I::k=0;
}
namespace acme {
int m(){ ::legacy::R<int> r; return g(r)+::legacy::R<int>::h+r.f()+::legacy::R<int>::I::k+::legacy::R<int>::e0; }
}
template struct legacy::R<char>;
int u(){ return legacy::R<long>::h + ::acme::m(); }
int main(){ return u() == 2 ? 0 : 1; }
";

#[test]
fn a_class_template_with_its_members_stays_while_its_user_moves() {
    for compat in ["19", "22"] {
        let sources = Sources::new("", REPRO);
        sources.check(compat, |fe| {
            let s = session(fe, REPRO, &[(0, &cut_at("int m()"))])
                .unwrap_or_else(|e| panic!("{:?} {:?} {:?}", e.reason, e.opening, e.decl));
            // The retained template is named from the moved function.
            for (needle, role) in [
                ("R<int> r", RefRole::Template),
                ("R<int>::h+", RefRole::Nns),
                ("R<int>::I::k+", RefRole::Nns),
                ("R<int>::e0", RefRole::Nns),
            ] {
                let id = row_at(fe, REPRO, needle, role);
                assert_eq!(as_written(fe, &s, id), Err(R::QualifierUnstable), "{needle}");
                assert_eq!(rooted(fe, &s, id, 0), Ok("legacy".to_owned()), "{needle}");
            }
            // The hidden friend is still found through its class.
            let g = row_at(fe, REPRO, "g(r)", RefRole::Expr);
            assert_eq!(as_written(fe, &s, g), Ok(String::new()));
            assert_eq!(s.projected_ref_owner(g), Err(R::NotNamespaceMember));
            assert_eq!(rooted(fe, &s, g, 0), Err(R::NotNamespaceMember));
            // The member definitions and the explicit instantiation stay.
            for (needle, role) in [
                ("R<T>::h=0", RefRole::Nns),
                ("R<T>::f()", RefRole::Nns),
                ("R<T>::I::k=0", RefRole::Nns),
                ("legacy::R<char>", RefRole::Nns),
                ("R<char>", RefRole::SpecTarget),
                ("legacy::R<long>", RefRole::Nns),
            ] {
                assert_eq!(
                    as_written(fe, &s, row_at(fe, REPRO, needle, role)),
                    Ok(String::new()),
                    "{needle}"
                );
            }
            let m = row_at(fe, REPRO, "m(); }", RefRole::Expr);
            assert_eq!(rooted(fe, &s, m, 1), Ok("acme".to_owned()));
        });
        clang(&sources, compat, REPRO_EDITED, None);
        clang(
            &sources,
            compat,
            &REPRO_EDITED.replace("g(r)", "::legacy::g(r)"),
            Some("no member named 'g' in namespace 'legacy'"),
        );
    }
}

#[test]
fn instantiated_member_definitions_write_no_text() {
    let nested = "namespace legacy {
template<class T> struct R { struct I { static int k; }; };
template<class T> int R<T>::I::k=0;
int m(){ return R<int>::I::k; }
}
template struct legacy::R<char>;
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", nested);
        sources.check(compat, |fe| {
            let s = session(fe, nested, &[(0, &cut_at("int m()"))])
                .unwrap_or_else(|e| panic!("{:?} {:?} {:?}", e.reason, e.opening, e.decl));
            let r = row_at(fe, nested, "R<int>::I::k", RefRole::Nns);
            assert_eq!(rooted(fe, &s, r, 0), Ok("legacy".to_owned()));
        });
        clang(
            &sources,
            compat,
            "namespace legacy {
template<class T> struct R { struct I { static int k; }; };
template<class T> int R<T>::I::k=0;
}
namespace acme {
int m(){ return ::legacy::R<int>::I::k; }
}
template struct legacy::R<char>;
int main(){ return acme::m(); }
",
            None,
        );
    }
}

#[test]
fn a_declarator_left_behind_by_its_namespace_refuses() {
    let definition = "namespace legacy {
template<class T> struct R { static int h; };
template<class T> int R<T>::h=0;
int m(){ return R<int>::h; }
}
";
    let instantiation = "namespace legacy {
template<class T> struct R { int f(){return 1;} };
template struct R<char>;
int m(){ R<int> r; return r.f(); }
}
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", definition);
        sources.check(compat, |fe| {
            let s = session(fe, definition, &[(0, &cut_at("template<class T> int R<T>::h"))])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            let r = row_at(fe, definition, "R<T>::h=0", RefRole::Nns);
            assert_eq!(as_written(fe, &s, r), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, r, 0), Err(R::QualifierUnstable));
        });
        clang(
            &sources,
            compat,
            "namespace legacy { template<class T> struct R { static int h; }; }
namespace acme { template<class T> int ::legacy::R<T>::h=0; }
int main(){}
",
            Some("cannot define or redeclare 'h' here"),
        );
        let sources = Sources::new("", instantiation);
        sources.check(compat, |fe| {
            let s = session(fe, instantiation, &[(0, &cut_at("template struct R<char>"))])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            let r = row_at(fe, instantiation, "R<char>", RefRole::SpecTarget);
            assert_eq!(as_written(fe, &s, r), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, r, 0), Err(R::QualifierUnstable));
        });
        clang(
            &sources,
            compat,
            "namespace legacy { template<class T> struct R { int f(){return 1;} }; }
namespace acme { template struct ::legacy::R<char>; }
int main(){}
",
            Some("not in a namespace enclosing 'legacy'"),
        );
    }
}

/// The explicit-instantiation directive has a written site even when
/// instantiating the initializer materializes a separate specialization
/// declaration ([temp.explicit]).
#[test]
fn an_explicit_variable_instantiation_is_placed_by_its_directive() {
    let src = "namespace legacy {
template<class T> int var = 2;
int keep = 1;
template int var<int>;
int moves = 5;
}
int use(){ return legacy::var<int> - 2; }
";
    let file_scope = src
        .replace("template int var<int>;\n", "")
        .replace("int use()", "template int legacy::var<int>;\nint use()");
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let inst = row_at(fe, src, "var<int>;", RefRole::SpecTarget);
            let read = row_at(fe, src, "var<int> -", RefRole::Expr);
            let retained = session(fe, src, &[(0, &cut_at("int moves"))]).unwrap();
            assert!(retained.unplaced_members().is_empty());
            assert_eq!(as_written(fe, &retained, inst), Ok(String::new()));
            assert_eq!(rooted(fe, &retained, inst, 0), Err(R::GccPortability));
            assert_eq!(rooted(fe, &retained, read, 1), Ok("legacy".to_owned()));

            let moved = session(fe, src, &[(0, &cut_at("template int var<int>"))]).unwrap();
            assert!(moved.unplaced_members().is_empty());
            assert_eq!(rooted(fe, &moved, inst, 0), Err(R::QualifierUnstable));
            let primary = fe
                .ast
                .decls
                .ids()
                .find(|&d| fe.ast.decls.get(d).kind() == DeclKind::VarTemplate)
                .unwrap();
            let directive = fe
                .ast
                .decls
                .ids()
                .find(|&d| fe.ast.decls.get(d).misc().expl_inst_directive())
                .unwrap();
            let (lo, hi) = split_decl_file_spans(fe.ast, fe.sm, directive)[0].unwrap();
            assert_eq!(
                moved.split_redeclarations(primary),
                Ok(SplitRedeclarations::Opposite(vec![SplitRedeclaration {
                    decl: directive,
                    span: Span::new(lo, hi),
                    side: Moved,
                }]))
            );
        });
        let file_sources = Sources::new("", &file_scope);
        file_sources.check(compat, |fe| {
            let inst = row_at(fe, &file_scope, "var<int>;", RefRole::SpecTarget);
            let retained = session(fe, &file_scope, &[(0, &cut_at("int moves"))]).unwrap();
            assert!(retained.unplaced_members().is_empty());
            assert_eq!(rooted(fe, &retained, inst, 1), Ok("legacy".to_owned()));
        });
        clang(
            &sources,
            compat,
            "namespace legacy { template<class T> int var = 2; int keep = 1;
template int var<int>; }
namespace acme { int moves = 5; }
int main(){ return ::legacy::var<int> == 2 && acme::moves == 5 ? 0 : 1; }
",
            None,
        );
        clang(
            &file_sources,
            compat,
            "namespace legacy { template<class T> int var = 2; int keep = 1; }
namespace acme { int moves = 5; }
template int ::legacy::var<int>;
int main(){ return ::legacy::var<int> == 2 && acme::moves == 5 ? 0 : 1; }
",
            None,
        );
        clang(
            &sources,
            compat,
            "namespace legacy { template<class T> int var = 2; int keep = 1; }
namespace acme { template int ::legacy::var<int>; int moves = 5; }
int main(){ return ::legacy::var<int> == 2 && acme::moves == 5 ? 0 : 1; }
",
            Some("not in a namespace enclosing 'legacy'"),
        );
    }
}

#[test]
fn a_moved_variable_template_still_checks_each_instantiation_directive() {
    let in_namespace = "namespace legacy {
int keep = 1;
template<class T> int var = 2;
int tail = 3;
template int var<int>;
}
int use() { return legacy::var<int> - 2; }
";
    let file_scope = in_namespace
        .replace("template int var<int>;\n", "")
        .replace("int use()", "template int legacy::var<int>;\nint use()");
    let retargeted = "namespace legacy { int keep = 1; }
namespace acme { template<class T> int var = 2; }
namespace legacy { int tail = 3; }
template int ::acme::var<int>;
int main() { return ::acme::var<int> - 2; }
";
    for compat in ["19", "22"] {
        for (src, directive_prefix, rooted_path) in
            [(in_namespace, 0, Err(R::QualifierUnstable)), (&file_scope, 1, Ok("acme".to_owned()))]
        {
            let sources = Sources::new("", src);
            sources.check(compat, |fe| {
                let plan: Plan<'_> = &[(
                    0,
                    &[
                        (None, Some("template<class T>"), Retained),
                        (Some("template<class T>"), Some("int tail"), Moved),
                        (Some("int tail"), None, Retained),
                    ],
                )];
                let s = session(fe, src, plan).unwrap();
                assert!(s.unplaced_members().is_empty(), "c{compat}: {src}");
                let inst = row_at(fe, src, "var<int>;", RefRole::SpecTarget);
                assert_eq!(as_written(fe, &s, inst), Err(R::QualifierUnstable), "c{compat}: {src}");
                assert_eq!(rooted(fe, &s, inst, directive_prefix), rooted_path, "c{compat}: {src}");
                let read = row_at(fe, src, "var<int> -", RefRole::Expr);
                assert_eq!(rooted(fe, &s, read, 1), rooted_path, "c{compat}: {src}");
            });
        }
        clang(&Sources::new("", &file_scope), compat, retargeted, None);
    }
}

#[test]
fn a_variable_template_with_multiple_instantiation_occurrences_uses_written_placement() {
    let implicit_first = "namespace legacy {
template<class T> int var = 2;
int before = var<int>;
template int var<int>;
int moves = 5;
}
int use() { return legacy::var<int> - 2; }
";
    let extern_first =
        implicit_first.replace("int before = var<int>;", "extern template int var<int>;");
    let partial = "namespace legacy {
template<class T> int var = 2;
template<class T> int var<T*> = 3;
template int var<int*>;
int moves = 5;
}
int use() { return legacy::var<int*> - 3; }
";
    for compat in ["19", "22"] {
        for (src, directive, read) in [
            (implicit_first, "var<int>;\nint moves", "var<int> -"),
            (&extern_first, "var<int>;\nint moves", "var<int> -"),
            (partial, "var<int*>;", "var<int*> -"),
        ] {
            let sources = Sources::new("", src);
            sources.check(compat, |fe| {
                let inst = row_at(fe, src, directive, RefRole::SpecTarget);
                let read = row_at(fe, src, read, RefRole::Expr);
                let retained = session(fe, src, &[(0, &cut_at("int moves"))]).unwrap();
                assert!(retained.unplaced_members().is_empty(), "c{compat}: {src}");
                assert_eq!(
                    rooted(fe, &retained, inst, 0),
                    Err(R::GccPortability),
                    "c{compat}: {src}"
                );
                assert_eq!(
                    rooted(fe, &retained, read, 1),
                    Ok("legacy".to_owned()),
                    "c{compat}: {src}"
                );

                let definition = src.rfind("template int var").unwrap();
                let moved = session(fe, src, &[(0, &cut_at(&src[definition..]))]).unwrap();
                assert!(moved.unplaced_members().is_empty(), "c{compat}: {src}");
                assert_eq!(
                    rooted(fe, &moved, inst, 0),
                    Err(R::QualifierUnstable),
                    "c{compat}: {src}"
                );
            });
        }
    }
}

#[test]
fn written_variable_template_member_and_specialization_owners_survive_a_cut() {
    let member = "namespace legacy {
struct S { template<class T> static int var; };
template<class T> int S::var = 2;
template int S::var<int>;
int moves = 5;
}
int use() { return legacy::S::var<int> - 2; }
";
    let member_template = "namespace legacy {
template<class T> struct S { template<class U> static int var; };
template<class T> template<class U> int S<T>::var = 2;
template int S<int>::var<int>;
int moves = 5;
}
int use() { return legacy::S<int>::var<int> - 2; }
";
    let explicit_specialization = "namespace legacy {
template<class T> int var = 2;
template<> int var<int> = 3;
int moves = 5;
}
int use() { return legacy::var<int> - 3; }
";
    for compat in ["19", "22"] {
        for (src, needle, role) in [
            (member, "S::var<int> -", RefRole::Nns),
            (member_template, "S<int>::var<int> -", RefRole::Nns),
            (explicit_specialization, "var<int> -", RefRole::Expr),
        ] {
            let sources = Sources::new("", src);
            sources.check(compat, |fe| {
                let retained = session(fe, src, &[(0, &cut_at("int moves"))]).unwrap();
                assert!(retained.unplaced_members().is_empty(), "c{compat}: {src}");
                let row = row_at(fe, src, needle, role);
                assert_eq!(
                    rooted(fe, &retained, row, 1),
                    Ok("legacy".to_owned()),
                    "c{compat}: {src}"
                );
            });
        }
    }
}

/// The projected ordinary and associated sets must preserve the best viable
/// candidate ([basic.lookup.argdep]/1,3,4, [over.match.best]).
#[test]
fn an_argument_dependent_call_is_certified_by_its_candidates() {
    // The class and its namespace-scope function move with the caller.
    let together = "namespace legacy {
int keep();
struct A {};
int g(A){ return 2; }
int m(){ A a; return g(a); }
}
";
    // The class moves, the function it is passed to stays.
    let apart = "namespace legacy {
int keep();
struct A {};
int g(A){ return 2; }
int m(){ A a; return g(a); }
}
";
    // A retained overload hid a global function from the written call.
    let unhidden = "namespace legacy { template<class T> struct R; }
int g(legacy::R<int>&);
namespace legacy {
int g(long);
template<class T> struct R { friend int g(R){return 2;} };
int m(){ R<int> r; return g(r); }
}
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", together);
        sources.check(compat, |fe| {
            let s = session(fe, together, &[(0, &cut_at("struct A"))])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            assert_eq!(
                as_written(fe, &s, row_at(fe, together, "g(a)", RefRole::Expr)),
                Ok(String::new())
            );
        });
        clang(
            &sources,
            compat,
            "namespace legacy { int keep(); }
namespace acme { struct A {}; int g(A){ return 2; } int m(){ A a; return g(a); } }
int main(){ return acme::m() == 2 ? 0 : 1; }
",
            None,
        );
        let sources = Sources::new("", apart);
        sources.check(compat, |fe| {
            let plan: Plan<'_> = &[(
                0,
                &[
                    (None, Some("struct A"), Retained),
                    (Some("struct A"), Some("int g(A)"), Moved),
                    (Some("int g(A)"), Some("int m()"), Retained),
                    (Some("int m()"), None, Moved),
                ],
            )];
            let s = session(fe, apart, plan).unwrap_or_else(|e| panic!("{:?}", e.reason));
            let g = row_at(fe, apart, "g(a)", RefRole::Expr);
            assert_eq!(as_written(fe, &s, g), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, g, 0), Ok("legacy".to_owned()));
        });
        let edited = "namespace legacy { int keep(); }
namespace acme { struct A {}; }
namespace legacy { int g(::acme::A){ return 2; } }
namespace acme { int m(){ A a; return g(a); } }
int main(){ return acme::m() == 2 ? 0 : 1; }
";
        clang(&sources, compat, edited, Some("use of undeclared identifier 'g'"));
        clang(&sources, compat, &edited.replace("return g(a)", "return ::legacy::g(a)"), None);
        let sources = Sources::new("", unhidden);
        sources.check(compat, |fe| {
            let s = session(fe, unhidden, &[(1, &cut_at("int m()"))])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            let g = row_at(fe, unhidden, "g(r)", RefRole::Expr);
            assert_eq!(as_written(fe, &s, g), Err(R::QualifierUnstable));
        });
        clang(
            &sources,
            compat,
            "namespace legacy { template<class T> struct R; }
int g(legacy::R<int>&);
namespace legacy {
int g(long);
template<class T> struct R { friend int g(R){return 2;} };
}
namespace acme { int m(){ ::legacy::R<int> r; return g(r); } }
int main(){ return acme::m() == 2 ? 0 : 1; }
",
            Some("call to 'g' is ambiguous"),
        );
    }
}

#[test]
fn the_example_in_a_macro_opened_namespace() {
    let one = "#define OPEN namespace legacy {
#define CLOSE }
OPEN
template<class T> struct R { static int h; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
int m(){ R<int> r; return g(r)+R<int>::h; }
CLOSE
";
    let two = "#define OPEN namespace legacy {
#define CLOSE }
OPEN
template<class T> struct R { static int h; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
CLOSE
namespace legacy {
int m(){ R<int> r; return g(r)+R<int>::h; }
}
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", one);
        sources.check(compat, |fe| {
            let s = session(fe, one, &[(0, &cut_at("int m()"))])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            let r = row_at(fe, one, "R<int> r", RefRole::Template);
            assert_eq!(as_written(fe, &s, r), Err(R::QualifierUnstable));
            assert_eq!(rooted(fe, &s, r, 0), Ok("legacy".to_owned()));
            assert_eq!(
                as_written(fe, &s, row_at(fe, one, "g(r)", RefRole::Expr)),
                Ok(String::new())
            );
        });
        clang(
            &sources,
            compat,
            "#define OPEN namespace legacy {
#define CLOSE }
OPEN
template<class T> struct R { static int h; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
} namespace acme {
int m(){ ::legacy::R<int> r; return g(r)+::legacy::R<int>::h; }
CLOSE
int main(){ return acme::m() == 2 ? 0 : 1; }
",
            None,
        );
        let sources = Sources::new("", two);
        sources.check(compat, |fe| {
            // The macro-opened opening is left out of the plan: it stays.
            let s = session(fe, two, &[(1, &[(None, None, Moved)])])
                .unwrap_or_else(|e| panic!("{:?}", e.reason));
            let r = row_at(fe, two, "R<int> r", RefRole::Template);
            assert_eq!(rooted(fe, &s, r, 0), Ok("legacy".to_owned()));
            assert_eq!(
                as_written(fe, &s, row_at(fe, two, "g(r)", RefRole::Expr)),
                Ok(String::new())
            );
        });
        clang(
            &sources,
            compat,
            "#define OPEN namespace legacy {
#define CLOSE }
OPEN
template<class T> struct R { static int h; friend int g(R){return 2;} };
template<class T> int R<T>::h=0;
CLOSE
namespace acme {
int m(){ ::legacy::R<int> r; return g(r)+::legacy::R<int>::h; }
}
int main(){ return acme::m() == 2 ? 0 : 1; }
",
            None,
        );
    }
}

const UNPLACED_MEMBER: &str = "namespace legacy {
int stays = 7;
int unknown() { return stays; }
int moves = 5;
}
namespace legacy { int other = 3; }
int use() { return legacy::unknown() + legacy::stays + 1; }
";

#[test]
fn an_unplaced_member_only_refuses_queries_that_need_it() {
    use std::sync::Arc;

    use kiln_ast::modules::{Owner, UnitInfo};
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::Std;
    use kiln_parse::{ConstexprLimits, ParseOptions, parse_preprocessed};
    use kiln_pp::{PpOptions, Preprocessor};
    use kiln_sema::target::{Arch, Target};
    use kiln_source::{SourceManager, symbol::Interner};

    let src = UNPLACED_MEMBER;
    for compat in [19, 22] {
        let sources = Sources::new("", src);
        let sm = SourceManager::new();
        let file = sm.load_file(&sources.0.join("main.cpp")).unwrap();
        let interner = Arc::new(Interner::new());
        let sink = MemorySink::new();
        let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
        let std = Std::Cxx20;
        let mut pp_opts = PpOptions::new(std);
        pp_opts.parser_pragmas = true;
        pp_opts.pp_record = true;
        let mut pp = Preprocessor::new(&sm, &diags, &interner, pp_opts);
        pp.enter_main_file(file);
        let parse_opts = ParseOptions {
            std,
            clang_compat: compat,
            decl_extents: true,
            written_refs: true,
            ..ParseOptions::default()
        };
        let (parsed, pp) = parse_preprocessed(
            pp,
            Arc::clone(&interner),
            &diags,
            Target::for_arch(Arch::X86_64),
            &parse_opts,
            ConstexprLimits::default(),
        );
        assert!(sink.take().is_empty());
        let mut ast = parsed.ast;
        let decl = |name| {
            let name = interner.intern(name);
            ast.decls.ids().find(|&d| ast.decls.get(d).name().as_ident() == Some(name)).unwrap()
        };
        let unknown = decl("unknown");
        let stays = decl("stays");
        let openings: Vec<_> = ast.namespace_defs().map(|ns| ns.decl).collect();

        // Retain the parser's lookup and extent tables while modeling a
        // declaration attributed to another module unit.
        ast.modules.units.resize_with(2, UnitInfo::default);
        ast.modules.set_owner_from(unknown, Owner { unit: 1, ..Owner::default() });
        ast.modules.set_owner_from(DeclId::new(unknown.index() + 1), Owner::default());
        let cut = sm.loc(file, u32::try_from(src.find("int moves").unwrap()).unwrap());
        let segs = [
            OpeningWrapSegment {
                opening: openings[0],
                start: None,
                end: Some(cut),
                side: Retained,
            },
            OpeningWrapSegment { opening: openings[0], start: Some(cut), end: None, side: Moved },
        ];
        let acme = interner.intern("acme");
        let record = pp.record().unwrap();
        let split =
            RequalSession::with_split_segments(&ast, &sm, record, &openings[..1], &segs, acme, &[])
                .unwrap();
        assert_eq!(
            split.unplaced_members(),
            &[kiln_driver::UnplacedMember { opening: openings[0], decl: unknown }]
        );
        assert_eq!(split.projected_owner(unknown), Err(R::NoEvidence));
        assert_eq!(split.split_redeclarations(unknown), Err(R::NoEvidence));
        let owner = NsRef::Real(ast.first(openings[0]));
        assert_eq!(split.projected_owner(stays), Ok(owner));
        assert_eq!(split.split_redeclarations(stays), Ok(SplitRedeclarations::Opposite(vec![])));

        let row = |needle: &str| {
            let offset = u32::try_from(src.find(needle).unwrap()).unwrap();
            ast.written_refs
                .iter()
                .find(|(_, r)| r.role == RefRole::Expr && r.range.lo == sm.loc(file, offset))
                .unwrap()
                .0
        };
        // An owner query, lookup of the unplaced name, and lookup at a site
        // inside its declaration fail. The other name remains certified.
        assert_eq!(
            respell_admissible(&split, row("unknown() +"), 1, owner, false),
            Err(R::NoEvidence)
        );
        assert_eq!(split.split_ref_redeclarations(row("unknown() +")), Err(R::NoEvidence));
        assert_eq!(
            respell_admissible(&split, row("stays; }"), 0, NsRef::Real(ast.tu), false),
            Err(R::NoEvidence)
        );
        assert_eq!(
            respell_admissible(&split, row("stays + 1"), 1, owner, false),
            Ok(vec![interner.intern("legacy")])
        );
        let retained =
            RequalSession::with_retained_openings(&ast, &sm, record, &openings[1..], acme, &[])
                .unwrap();
        assert!(retained.unplaced_members().is_empty());
        assert_eq!(retained.projected_owner(unknown), Ok(owner));
    }
}

/// Associated namespaces include the inline namespace set of an argument's
/// namespace ([basic.lookup.argdep]/3,4, [over.match.best]).
#[test]
fn a_staying_adl_call_follows_moved_classes_and_inline_namespaces() {
    for (before, body, path) in [
        ("", "struct A { friend int g(A) { return 7; } };", "acme"),
        ("", "inline namespace v { struct A {}; }\nint g(A) { return 7; }", "acme::v"),
        (
            "namespace trap { template<class T> int g(T&) { return 9; } }",
            "using namespace trap; struct A { friend int g(A) { return 7; } };",
            "acme",
        ),
    ] {
        let src = format!(
            "{before}\nnamespace legacy {{ {body} }}\nint use() {{ legacy::A a; return g(a); }}\n"
        );
        for compat in ["19", "22"] {
            let sources = Sources::new("", &src);
            sources.check(compat, |fe| {
                let plan: Plan<'_> = &[(0, &[(None, None, Moved)])];
                let s = session(fe, &src, plan).unwrap();
                let g = row_at(fe, &src, "g(a)", RefRole::Expr);
                assert_eq!(as_written(fe, &s, g), Ok(String::new()));
                let a = row_at(fe, &src, "A a;", RefRole::Type);
                let owner = s.projected_ref_owner(a).unwrap();
                assert!(matches!(owner, NsRef::New(_)));
                assert_eq!(rooted(fe, &s, a, 1), Ok(path.to_owned()));
            });
            let edited = format!(
                "{}\nint main() {{ return use() == 7 ? 0 : 1; }}\n",
                src.replace("namespace legacy", "namespace acme")
                    .replace("legacy::A", &format!("::{path}::A")),
            );
            clang(&sources, compat, &edited, None);
        }
    }
}

/// A namespace found by ordinary lookup prevents the hidden friend call
/// from keeping its selection ([basic.lookup.argdep]/1).
#[test]
fn a_new_namespace_can_block_a_staying_adl_call() {
    let src = "namespace legacy {
    struct A { friend int acme(A) { return 7; } };
    int moved;
}
int main() { return acme(legacy::A{}) == 7 ? 0 : 1; }
";
    let edited = src.replace("int moved;", "} namespace acme { int moved;");
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let split = session(fe, src, &[(0, &cut_at("int moved"))]).unwrap();
            let call = row_at(fe, src, "acme(legacy::A", RefRole::Expr);
            assert_eq!(as_written(fe, &split, call), Err(R::QualifierUnstable));
        });
        clang(&sources, compat, src, None);
        clang(&sources, compat, &edited, Some("namespace name"));
    }
}

#[test]
fn a_cut_cannot_straddle_a_written_member_specialization() {
    let src = "namespace legacy {
template<class T> struct R { static int n; };
template<> int R<int>::n = 7;
}
";
    for compat in ["19", "22"] {
        Sources::new("", src).check(compat, |fe| {
            let cut = "n = 7";
            let refusal = session(fe, src, &[(0, &cut_at(cut))]).unwrap_err();
            assert_eq!(refusal.reason, R::UnsupportedForm);
            assert_eq!(refusal.opening, Some(opening(fe, "main.cpp", "legacy")));
            assert_eq!(
                refusal.boundary,
                Some(
                    fe.sm
                        .loc(fe.main_file.unwrap(), u32::try_from(src.find(cut).unwrap()).unwrap())
                )
            );
            let decl = refusal.decl.unwrap();
            assert_eq!(
                fe.ast.decls.get(decl).name().as_ident(),
                Some(fe.ast.symbols().intern("n"))
            );
        });
    }
}

#[test]
fn a_macro_opening_can_keep_its_header_and_move_all_written_members() {
    let src = "#define OPEN namespace legacy {
OPEN
int move_me = 5;
}
OPEN
int keep = 7;
}
int main() { return legacy::move_me + legacy::keep == 12 ? 0 : 1; }
";
    let edited = "#define OPEN namespace legacy {
OPEN
} namespace acme {
int move_me = 5;
}
OPEN
int keep = 7;
}
int main() { return acme::move_me + legacy::keep == 12 ? 0 : 1; }
";
    for compat in ["19", "22"] {
        let sources = Sources::new("", src);
        sources.check(compat, |fe| {
            let s = session(fe, src, &[(0, &cut_at("int move_me"))]).unwrap();
            let moved = row_at(fe, src, "move_me +", RefRole::Expr);
            let kept = row_at(fe, src, "keep ==", RefRole::Expr);
            assert_eq!(rooted(fe, &s, moved, 1), Ok("acme".to_owned()));
            assert_eq!(rooted(fe, &s, kept, 1), Ok("legacy".to_owned()));
        });
        clang(&sources, compat, edited, None);
    }
}
