//! WP-5428: the public proof that nothing of a written using-directive's
//! nominee stays on the retained side of a split. Reduced from real code: a
//! refactoring client respells a wholly moved relative nomination
//! (`using namespace sys::fs;` under `using namespace legacy;`, where
//! `legacy::sys` splits and `legacy::sys::fs` moves whole) to
//! `using namespace ::acme::sys::fs;`. [namespace.udir], [namespace.def],
//! [namespace.alias], [namespace.memdef], [basic.lookup.qual].
//!
//! `split_retained_emptiness` is the guard, and the session reads the
//! directive as nominating the moved namespace only when it is `Empty`:
//! every case checks that agreement.

use std::fmt::Write as _;
use std::process::Command;

use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::SyntheticUsing;
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitDirectiveId, SplitNomineeEmptiness, SplitSide,
    projected_respell_target, respell_admissible_projected,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

use SplitNomineeEmptiness as E;

/// The top-level `legacy` openings: 0 holds `sys::fs` and `sys::g`, 1 the
/// kept `sys::keep`, 2 the moved `Base`, 3 the kept `stay`.
const OPENINGS: &str = "\
namespace legacy { namespace sys { namespace fs { int h() { return 0; } } int g() { return 0; } } }
namespace legacy { namespace sys { int keep() { return 0; } } }
namespace legacy { struct Base { int v = 1; }; }
namespace legacy { int stay() { Base b; return b.v - 1; } }
";
/// The policy moves every opening but those of `stay` and `sys::keep`.
const MOVED: [usize; 2] = [0, 2];
/// The directive in a function body, at namespace scope, in a member function.
const PLACEMENTS: [(&str, &str); 3] = [
    ("function body", "int use() { using namespace sys::fs; return h(); }\n"),
    ("translation unit", "using namespace sys::fs;\nint use() { return h(); }\n"),
    (
        "member function",
        "struct M { int use() { using namespace sys::fs; return h(); } };\nint use() { return M().use(); }\n",
    ),
];
const MAIN: &str = "int main() { return stay() + sys::g() + sys::keep() + use(); }\n";

/// The unit with `extra` (more openings) before the directive's
/// `using namespace legacy;`.
fn program(extra: &str, placement: &str) -> String {
    format!("{OPENINGS}{extra}using namespace legacy;\n{placement}{MAIN}")
}

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle:?}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn file_of(fe: &FrontEnd<'_, '_>, decl: DeclId) -> String {
    let loc = fe.sm.expansion_loc(fe.ast.decls.get(decl).loc());
    let (file, _) = fe.sm.offset_of(loc).unwrap();
    Path::new(fe.sm.file_name(file)).file_name().unwrap().to_string_lossy().into_owned()
}

fn named(fe: &FrontEnd<'_, '_>, decl: DeclId, name: &str) -> bool {
    fe.ast.decls.get(decl).name().as_ident().is_some_and(|s| fe.ast.symbols().as_str(s) == name)
}

/// The `nth` opening of namespace `name` in `file`.
fn nth_opening(fe: &FrontEnd<'_, '_>, file: &str, name: &str, nth: usize) -> DeclId {
    fe.ast
        .namespace_defs()
        .filter(|n| named(fe, n.decl, name) && file_of(fe, n.decl) == file)
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name} opening {nth} in {file}"))
        .decl
}

/// The only non-namespace declaration named `name`.
fn decl(fe: &FrontEnd<'_, '_>, name: &str) -> DeclId {
    let ast = fe.ast;
    let found: Vec<_> = ast
        .decls
        .ids()
        .filter(|&d| ast.decls.get(d).kind() != kiln_ast::decl::DeclKind::Namespace)
        .filter(|&d| named(fe, d, name))
        .collect();
    let [d] = found[..] else { panic!("{} declarations named {name}", found.len()) };
    d
}

/// The `nth` declaration of `kind` written in `main.cpp`.
fn nth_of_kind(fe: &FrontEnd<'_, '_>, kind: kiln_ast::decl::DeclKind, nth: usize) -> DeclId {
    let ast = fe.ast;
    ast.decls
        .ids()
        .filter(|&d| {
            let node = ast.decls.get(d);
            node.kind() == kind
                && !node.has(kiln_ast::decl::DeclFlags::IMPLICIT)
                && node.loc().is_file()
                && file_of(fe, d) == "main.cpp"
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {kind:?} {nth}"))
}

/// The `using namespace sys::fs;` row: the row of the only written
/// using-directive that nominates `fs`.
fn directive_row(fe: &FrontEnd<'_, '_>) -> WrittenRefId {
    let ast = fe.ast;
    let fs = ast.primary_context(nth_opening(fe, "main.cpp", "fs", 0));
    let rows: Vec<_> = ast
        .written_refs
        .iter()
        .filter(|(_, r)| r.role == RefRole::UsingDirective)
        .filter(|(_, r)| {
            r.enclosing
                .and_then(|d| ast.using_target(d))
                .is_some_and(|t| ast.primary_context(t) == fs)
        })
        .map(|(id, _)| id)
        .collect();
    let [row] = rows[..] else { panic!("{} directive rows", rows.len()) };
    row
}

fn names(fe: &FrontEnd<'_, '_>, path: &[Symbol]) -> String {
    path.iter().map(|s| s.as_str(fe.ast.symbols())).collect::<Vec<_>>().join("::")
}

/// A split of `src` (and `header`), with the `MOVED` openings of `main.cpp`
/// moved whole, `added` directives (needle in `main.cpp`, rooted path) and
/// `forwarders` (needle in `main.cpp`) that bring the moved `h` back.
struct Split<'a> {
    header: &'a str,
    src: &'a str,
    added: &'a [(&'a str, &'a [&'a str])],
    forwarders: &'a [&'a str],
    std: &'a str,
}

impl<'a> Split<'a> {
    fn new(src: &'a str) -> Self {
        Self { header: "", src, added: &[], forwarders: &[], std: "-std=c++20" }
    }

    /// Runs `check` on the session built by both split constructors at both
    /// compatibility levels, with the fixture's `fs` namespace.
    fn check(
        &self,
        check: impl Fn(&FrontEnd<'_, '_>, &RequalSession<'_, '_>, DeclId, &str) + Sync,
    ) {
        let sources = Sources::new(self.header, self.src);
        for compat in ["19", "22"] {
            sources.check_with_args(compat, &[self.std], |fe| {
                let ast = fe.ast;
                let sym = |s: &str| ast.symbols().intern(s);
                let openings: Vec<_> =
                    MOVED.iter().map(|&nth| nth_opening(fe, "main.cpp", "legacy", nth)).collect();
                let paths: Vec<Vec<_>> =
                    self.added.iter().map(|(_, p)| p.iter().map(|c| sym(c)).collect()).collect();
                let added: Vec<_> = self
                    .added
                    .iter()
                    .zip(&paths)
                    .map(|((needle, _), path)| AddedUsingDirective {
                        at: at(fe, self.src, needle),
                        written: path,
                        rooted: true,
                        target: path,
                        at_boundary: None,
                    })
                    .collect();
                let fs = nth_opening(fe, "main.cpp", "fs", 0);
                let segments: Vec<_> = openings
                    .iter()
                    .map(|&opening| OpeningWrapSegment {
                        opening,
                        start: None,
                        end: None,
                        side: SplitSide::Moved,
                    })
                    .collect();
                let pp = fe.pp.record().unwrap();
                let sessions = [
                    (
                        "openings",
                        RequalSession::with_retained_openings(
                            ast,
                            fe.sm,
                            pp,
                            &openings,
                            sym("acme"),
                            &added,
                        )
                        .map_err(|e| format!("{e:?}")),
                    ),
                    (
                        "segments",
                        RequalSession::with_split_segments(
                            ast,
                            fe.sm,
                            pp,
                            &openings,
                            &segments,
                            sym("acme"),
                            &added,
                        )
                        .map_err(|e| format!("{e:?}")),
                    ),
                ];
                let holder = [sym("acme"), sym("sys"), sym("fs")];
                for (label, session) in sessions {
                    let ctx = format!("c{compat} {label}");
                    let session = session.unwrap_or_else(|e| panic!("{ctx}: {e}"));
                    let specs: Vec<_> = self
                        .forwarders
                        .iter()
                        .map(|needle| SyntheticUsing {
                            file: fe.main_file.unwrap(),
                            offset: u32::try_from(self.src.find(needle).unwrap()).unwrap(),
                            scope: NsRef::Real(ast.primary_context(fs)),
                            qualifier: &holder,
                            name: DeclName::ident(sym("h")),
                        })
                        .collect();
                    let session = session
                        .with_forwarders(&specs)
                        .unwrap_or_else(|e| panic!("{ctx}: forwarders {e:?}"));
                    check(fe, &session, fs, &ctx);
                }
            });
        }
    }
}

/// The internal reading of the directive and the public proof agree: the
/// session reads `using namespace sys::fs;` as nominating the moved
/// namespace by a respelling (lists it in `respelled_directives`) exactly
/// when `split_retained_emptiness` is `Empty`, and then its whole-nomination
/// target is the moved namespace.
fn agrees(fe: &FrontEnd<'_, '_>, session: &RequalSession<'_, '_>, fs: DeclId, ctx: &str) {
    let row = directive_row(fe);
    let empty = session.split_retained_emptiness(fs) == Ok(E::Empty);
    let listed = session.respelled_directives().contains(&row);
    assert_eq!(listed, empty, "{ctx}: internal reading vs public proof");
    if empty {
        let target = projected_respell_target(session, row, 2);
        assert!(matches!(target, Ok(NsRef::New(_))), "{ctx}: {target:?}");
    }
}

/// Checks the retained answer for `fs` in `src` and the agreement.
fn retained(split: &Split<'_>, want: impl Fn(&FrontEnd<'_, '_>) -> SplitNomineeEmptiness + Sync) {
    split.check(|fe, session, fs, ctx| {
        assert_eq!(session.split_retained_emptiness(fs), Ok(want(fe)), "{ctx}");
        agrees(fe, session, fs, ctx);
    });
}

/// Compiles and runs `program` with clang++-19 and clang++-22.
fn oracle(program: &str, error: Option<&str>) {
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, program, error);
    }
}

/// The edited unit: the moved openings renamed, `Base` and `sys::g`
/// respelled where the kept code names them, and the directive as given.
fn edited(placement: &str, directive: &str) -> String {
    let openings = OPENINGS
        .replacen(
            "namespace legacy { namespace sys { namespace fs",
            "namespace acme { namespace sys { namespace fs",
            1,
        )
        .replace("namespace legacy { struct Base", "namespace acme { struct Base")
        .replace("Base b;", "::acme::Base b;");
    let main = MAIN.replace("sys::g()", "::acme::sys::g()");
    format!(
        "{openings}using namespace legacy;\n{}{main}",
        placement.replace("using namespace sys::fs;", directive)
    )
}

/// The headline: at each placement, both split constructors prove that
/// nothing of `legacy::sys::fs` stays retained, the directive is listed for
/// respelling and certifies `::acme::sys::fs`. clang accepts the original
/// and the edited text and rejects the edited text with the old spelling.
#[test]
fn wholly_moved_nominee_has_an_empty_retained_part() {
    for (placement, text) in PLACEMENTS {
        let src = program("", text);
        Split::new(&src).check(|fe, session, fs, ctx| {
            let ctx = format!("{placement} {ctx}");
            assert_eq!(session.split_retained_emptiness(fs), Ok(E::Empty), "{ctx}");
            // Every opening of the nominee names it.
            let any = fe.ast.namespace_defs().filter(|n| named(fe, n.decl, "fs")).map(|n| n.decl);
            for opening in any {
                assert_eq!(session.split_retained_emptiness(opening), Ok(E::Empty), "{ctx}");
            }
            agrees(fe, session, fs, &ctx);
            let row = directive_row(fe);
            assert_eq!(session.respelled_directives(), vec![row], "{ctx}");
            let path = respell_admissible_projected(session, row, 2, true).map(|p| names(fe, &p));
            assert_eq!(path.as_deref(), Ok("acme::sys::fs"), "{ctx}");
            // The moved counterpart is the other side: it holds `h`.
            assert_eq!(session.split_nominee_emptiness(fs), Ok(E::Declaration(decl(fe, "h"))));
        });
        oracle(&src, None);
        oracle(&edited(text, "using namespace ::acme::sys::fs;"), None);
        oracle(
            &edited(text, "using namespace sys::fs;"),
            Some("no namespace named 'fs' in namespace 'legacy::sys'"),
        );
    }
}

/// The nominee in a header, with moved nested and inline namespaces, and a
/// later moved opening of it in another file of the unit: still wholly moved.
#[test]
fn wholly_moved_nominee_across_files_has_an_empty_retained_part() {
    let header = "namespace legacy { namespace sys { namespace fs { int hh();\n\
        namespace detail { int d(); } inline namespace v2 { int e(); } } } }\n";
    let src = format!("#include \"lookup.h\"\n{}", program("", PLACEMENTS[0].1));
    // The header opening moves too.
    let sources = Sources::new(header, &src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let mut openings: Vec<_> =
                MOVED.iter().map(|&nth| nth_opening(fe, "main.cpp", "legacy", nth)).collect();
            openings.push(nth_opening(fe, "lookup.h", "legacy", 0));
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap();
            let fs = nth_opening(fe, "lookup.h", "fs", 0);
            assert_eq!(session.split_retained_emptiness(fs), Ok(E::Empty), "c{compat}");
            agrees(fe, &session, fs, &format!("c{compat}"));
        });
    }
}

/// A name the nominee's moved part declares, an alias naming the nominee
/// from the retained root, an explicit specialization of a moved template
/// at a retained site, and a friend injected into the moved part leave
/// nothing in the retained part of the nominee.
#[test]
fn outside_references_and_out_of_line_members_leave_the_retained_part_empty() {
    let src = program(
        "",
        "namespace legacy { namespace F = sys::fs; }\nint use() { using namespace sys::fs; return h(); }\n",
    );
    Split::new(&src).check(|fe, session, fs, ctx| {
        assert_eq!(session.split_retained_emptiness(fs), Ok(E::Empty), "{ctx}");
        agrees(fe, session, fs, ctx);
    });
    let moved = OPENINGS.replacen(
        "int h() { return 0; }",
        "int h() { return 0; } template<class T> int t() { return 1; } struct C { friend int fr(C) { return 0; } };",
        1,
    );
    let src = format!(
        "{moved}namespace legacy {{ namespace sys {{ template<> int fs::t<int>() {{ return 0; }} }} }}\nusing namespace legacy;\n{}{MAIN}",
        PLACEMENTS[0].1
    );
    // The specialization is written in the opening of `sys::keep`.
    Split::new(&src).check(|fe, session, fs, ctx| {
        assert_eq!(session.split_retained_emptiness(fs), Ok(E::Empty), "{ctx}");
        agrees(fe, session, fs, ctx);
    });
}

/// A declaration of the nominee kept by policy, in the same file or in a
/// header of the unit.
#[test]
fn kept_declaration_of_the_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { int k() { return 0; } } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(decl(fe, "k")));
    let src = format!("#include \"lookup.h\"\n{}", program("", PLACEMENTS[0].1));
    retained(&Split { header: kept, ..Split::new(&src) }, |fe| E::Declaration(decl(fe, "k")));
}

/// A kept declaration inside a linkage specification of the nominee.
#[test]
fn kept_declaration_in_a_linkage_specification_is_retained() {
    let kept =
        "namespace legacy { namespace sys { namespace fs { extern \"C++\" { int k(); } } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(decl(fe, "k")));
}

/// A nested namespace of the nominee with a kept member.
#[test]
fn nested_namespace_with_a_kept_member_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { namespace detail { int k() { return 0; } } } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(nth_opening(fe, "main.cpp", "detail", 0)));
}

/// An inline namespace of the nominee with a kept member.
#[test]
fn inline_namespace_with_a_kept_member_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { inline namespace v1 { int k() { return 0; } } } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(nth_opening(fe, "main.cpp", "v1", 0)));
}

/// A namespace alias declared in the nominee's retained opening.
#[test]
fn alias_in_the_retained_nominee_is_retained() {
    let kept =
        "namespace legacy { namespace sys { namespace fs { namespace up = ::legacy::sys; } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(decl(fe, "up")));
}

/// A written using-directive in the nominee's retained opening.
#[test]
fn using_directive_in_the_retained_nominee_is_retained() {
    let kept =
        "namespace legacy { namespace sys { namespace fs { using namespace ::legacy; } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| {
        // The first written directive in the file: OPENINGS has none.
        E::Declaration(nth_of_kind(fe, kiln_ast::decl::DeclKind::UsingDirective, 0))
    });
}

/// A using-declaration in the nominee's retained opening.
#[test]
fn using_declaration_in_the_retained_nominee_is_retained() {
    let kept =
        "namespace legacy { namespace sys { namespace fs { using ::legacy::sys::keep; } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| {
        E::Declaration(nth_of_kind(fe, kiln_ast::decl::DeclKind::Using, 0))
    });
}

/// A forwarder the client leaves in the nominee's retained part.
#[test]
fn forwarder_in_the_retained_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { /*paste*/ } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split { forwarders: &["/*paste*/"], ..Split::new(&src) }, |_| E::Forwarder(0));
}

/// An added directive placed in the nominee's retained opening.
#[test]
fn added_directive_in_the_retained_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { /*add*/ } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    let added: &[(&str, &[&str])] = &[("/*add*/", &["legacy", "sys"])];
    retained(&Split { added, ..Split::new(&src) }, |_| {
        E::AddedDirective(SplitDirectiveId::Inserted(0))
    });
}

/// An added directive that nominates the nominee's retained part.
#[test]
fn added_directive_nominating_the_retained_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    let added: &[(&str, &[&str])] = &[("int main", &["legacy", "sys", "fs"])];
    retained(&Split { added, ..Split::new(&src) }, |_| {
        E::AddedDirective(SplitDirectiveId::Inserted(0))
    });
}

/// An empty retained opening of the nominee keeps its retained part.
#[test]
fn empty_retained_opening_of_the_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| E::Declaration(nth_opening(fe, "main.cpp", "fs", 1)));
}

/// The nominee `sys` is itself split: `sys::keep` stays.
#[test]
fn split_nominee_is_retained() {
    let src = program("", PLACEMENTS[0].1);
    Split::new(&src).check(|fe, session, _, ctx| {
        let sys = nth_opening(fe, "main.cpp", "sys", 0);
        assert_eq!(
            session.split_retained_emptiness(sys),
            Ok(E::Declaration(decl(fe, "keep"))),
            "{ctx}"
        );
    });
}

/// A retained segment of a moved opening: a kept declaration of the
/// nominee after the cut.
#[test]
fn retained_segment_of_the_nominee_is_retained() {
    let cut = OPENINGS.replacen(
        "int g() { return 0; } } }",
        "int g() { return 0; } } /*cut*/ namespace sys { namespace fs { int k() { return 0; } } } }",
        1,
    );
    let src = format!("{cut}using namespace legacy;\n{}{MAIN}", PLACEMENTS[0].1);
    let sources = Sources::new("", &src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let first = nth_opening(fe, "main.cpp", "legacy", 0);
            let base = nth_opening(fe, "main.cpp", "legacy", 2);
            let cut = at(fe, &src, "/*cut*/");
            let segments = [
                OpeningWrapSegment {
                    opening: first,
                    start: None,
                    end: Some(cut),
                    side: SplitSide::Moved,
                },
                OpeningWrapSegment {
                    opening: first,
                    start: Some(cut),
                    end: None,
                    side: SplitSide::Retained,
                },
                OpeningWrapSegment {
                    opening: base,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                },
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[first, base],
                &segments,
                ast.symbols().intern("acme"),
                &[],
            )
            .unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let fs = nth_opening(fe, "main.cpp", "fs", 0);
            assert_eq!(session.split_retained_emptiness(fs), Ok(E::Declaration(decl(fe, "k"))));
            agrees(fe, &session, fs, &format!("c{compat}"));
        });
    }
}

/// A namespace outside the renamed one has no opening plan.
#[test]
fn namespace_outside_the_split_root_refuses() {
    let src =
        format!("namespace other {{ int o() {{ return 0; }} }}\n{}", program("", PLACEMENTS[0].1));
    Split::new(&src).check(|fe, session, _, ctx| {
        let other = nth_opening(fe, "main.cpp", "other", 0);
        assert_eq!(session.split_retained_emptiness(other), Err(RequalReason::NoEvidence), "{ctx}");
        assert_eq!(
            session.split_retained_emptiness(fe.ast.tu),
            Err(RequalReason::NoEvidence),
            "{ctx}"
        );
    });
}

/// `[module.import]`: an imported module can open the nominee outside this
/// unit's opening plans, so the proof refuses and the session no longer
/// reads the directive as nominating the moved namespace.
#[test]
fn module_import_refuses_the_retained_proof() {
    let src = format!("import prefix;\n{}", program("", PLACEMENTS[0].1));
    let compiler = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let sources = Sources::new("", &src);
    std::fs::write(sources.0.join("prefix.cppm"), "export module prefix;\n").unwrap();
    for compat in ["19", "22"] {
        let output = Command::new(&compiler)
            .current_dir(&sources.0)
            .args(["-std=c++20", &format!("-fclang-compat={compat}")])
            .args(["--precompile", "prefix.cppm", "-o", "prefix.pcm"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
        let module = format!("-fmodule-file=prefix={}", sources.0.join("prefix.pcm").display());
        sources.check_with_args(compat, &["-std=c++20", &module], |fe| {
            let ast = fe.ast;
            let openings: Vec<_> =
                MOVED.iter().map(|&nth| nth_opening(fe, "main.cpp", "legacy", nth)).collect();
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                ast.symbols().intern("acme"),
                &[],
            );
            let session = session.unwrap_or_else(|e| panic!("c{compat}: {e:?}"));
            let fs = nth_opening(fe, "main.cpp", "fs", 0);
            assert_eq!(session.split_retained_emptiness(fs), Err(RequalReason::NoEvidence));
            agrees(fe, &session, fs, &format!("c{compat}"));
            let row = directive_row(fe);
            // Without the proof the directive is not respelled to the moved
            // namespace.
            let path = respell_admissible_projected(&session, row, 2, true);
            assert_eq!(path, Err(RequalReason::UnsupportedForm), "c{compat}");
        });
    }
}

/// A class in the nominee's retained opening whose friend declaration
/// introduces a member of the nominee: the class itself stays.
#[test]
fn friend_injecting_class_in_the_retained_nominee_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { struct C { friend int fr(C) { return 0; } }; } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| {
        let class = fe.ast.members(nth_opening(fe, "main.cpp", "fs", 1)).next().unwrap();
        assert!(named(fe, class, "C"));
        E::Declaration(class)
    });
}

/// An explicit specialization of a moved template written in the nominee's
/// retained opening stays there.
#[test]
fn explicit_specialization_in_the_retained_nominee_is_retained() {
    let moved = OPENINGS.replacen(
        "int h() { return 0; }",
        "int h() { return 0; } template<class T> int t() { return 1; }",
        1,
    );
    let kept = "namespace legacy { namespace sys { namespace fs { template<> int t<int>() { return 0; } } } }\n";
    let src = format!("{moved}{kept}using namespace legacy;\n{}{MAIN}", PLACEMENTS[0].1);
    retained(&Split::new(&src), |fe| {
        let spec = fe.ast.members(nth_opening(fe, "main.cpp", "fs", 1)).next().unwrap();
        assert!(named(fe, spec, "t"));
        E::Declaration(spec)
    });
}

/// The scaling fixture of r1 F1: `fs` with `m` more members, and `d`
/// function bodies nominating it by `using namespace sys::fs;`.
fn scaled(m: usize, d: usize) -> String {
    let mut members = String::new();
    for i in 0..m {
        write!(members, "int m{i}(); ").unwrap();
    }
    let openings = OPENINGS.replacen(
        "int h() { return 0; } ",
        &format!("int h() {{ return 0; }} {members}"),
        1,
    );
    let mut uses = String::new();
    for i in 0..d {
        writeln!(uses, "int use{i}() {{ using namespace sys::fs; return h(); }}").unwrap();
    }
    format!("{openings}using namespace legacy;\n{uses}int use() {{ return use0(); }}\n{MAIN}")
}

/// The rows of every written using-directive that nominates `fs`.
fn fs_directive_rows(fe: &FrontEnd<'_, '_>, fs: DeclId) -> Vec<WrittenRefId> {
    let ast = fe.ast;
    let fs = ast.primary_context(fs);
    ast.written_refs
        .iter()
        .filter(|(_, r)| r.role == RefRole::UsingDirective)
        .filter(|(_, r)| {
            r.enclosing
                .and_then(|d| ast.using_target(d))
                .is_some_and(|t| ast.primary_context(t) == fs)
        })
        .map(|(id, _)| id)
        .collect()
}

/// Builds the split session of `scaled(m, d)` (c22, retained openings),
/// lists its respelled directives, and hands `check` the session, the
/// listing, the `fs` directive rows, `fs` and the time the session build and
/// listing took.
fn scaled_session(
    m: usize,
    d: usize,
    check: impl FnOnce(
        &RequalSession<'_, '_>,
        &[WrittenRefId],
        &[WrittenRefId],
        DeclId,
        std::time::Duration,
    ) + Send,
) {
    let src = scaled(m, d);
    Sources::new("", &src).check("22", |fe| {
        let ast = fe.ast;
        let openings: Vec<_> =
            MOVED.iter().map(|&nth| nth_opening(fe, "main.cpp", "legacy", nth)).collect();
        let fs = nth_opening(fe, "main.cpp", "fs", 0);
        let rows = fs_directive_rows(fe, fs);
        assert_eq!(rows.len(), d);
        let pp = fe.pp.record().unwrap();
        let acme = ast.symbols().intern("acme");
        let start = std::time::Instant::now();
        let session =
            RequalSession::with_retained_openings(ast, fe.sm, pp, &openings, acme, &[]).unwrap();
        let listed = session.respelled_directives();
        let elapsed = start.elapsed();
        check(&session, &listed, &rows, fs, elapsed);
    });
}

/// r1 F1 timings: the session build and directive listing at the
/// reviewer's sizes (directives / members of `fs`). Run with `--ignored
/// --nocapture`.
#[test]
#[ignore = "timing probe"]
fn retained_proof_scaling_timings() {
    for (d, m) in [(2000, 100), (2000, 400), (8000, 400)] {
        scaled_session(m, d, |_, listed, rows, _, elapsed| {
            assert!(rows.iter().all(|row| listed.contains(row)));
            eprintln!("WP-5428 timing d={d} m={m}: {elapsed:?}");
        });
    }
}

/// r1 F1: the proof is walked once per primary, whatever the number of
/// directives, and every later query (the internal listing or the public
/// proof) reuses it.
#[test]
fn retained_proof_is_walked_once_per_primary() {
    let mut walks = Vec::new();
    for d in [1, 40] {
        scaled_session(8, d, |session, listed, rows, fs, _| {
            assert!(rows.iter().all(|row| listed.contains(row)), "d={d}");
            let (walked, held) = session.split_retained_proof_walks().unwrap();
            assert!(walked > 0, "d={d}");
            assert_eq!(usize::try_from(walked).unwrap(), held, "d={d}: one walk per primary");
            assert_eq!(session.split_retained_emptiness(fs), Ok(E::Empty));
            assert_eq!(session.respelled_directives(), listed);
            assert_eq!(session.split_retained_proof_walks().unwrap(), (walked, held), "d={d}");
            walks.push(walked);
        });
    }
    assert_eq!(walks[0], walks[1], "the walks do not grow with the directives");
}

/// r1 F1: a forwarder installed after a query is an input of the proof, so
/// the session does not serve the proof it walked before the forwarder.
#[test]
fn forwarder_installed_after_a_query_is_retained() {
    let kept = "namespace legacy { namespace sys { namespace fs { /*paste*/ } } }\n";
    let src = program(kept, PLACEMENTS[0].1);
    Sources::new("", &src).check("22", |fe| {
        let ast = fe.ast;
        let sym = |s: &str| ast.symbols().intern(s);
        let openings: Vec<_> =
            MOVED.iter().map(|&nth| nth_opening(fe, "main.cpp", "legacy", nth)).collect();
        let fs = nth_opening(fe, "main.cpp", "fs", 0);
        let pp = fe.pp.record().unwrap();
        let session =
            RequalSession::with_retained_openings(ast, fe.sm, pp, &openings, sym("acme"), &[])
                .unwrap();
        let kept = nth_opening(fe, "main.cpp", "fs", 1);
        assert_eq!(session.split_retained_emptiness(fs), Ok(E::Declaration(kept)));
        let holder = [sym("acme"), sym("sys"), sym("fs")];
        let spec = SyntheticUsing {
            file: fe.main_file.unwrap(),
            offset: u32::try_from(src.find("/*paste*/").unwrap()).unwrap(),
            scope: NsRef::Real(ast.primary_context(fs)),
            qualifier: &holder,
            name: DeclName::ident(sym("h")),
        };
        let session = session.with_forwarders(&[spec]).unwrap();
        assert_eq!(session.split_retained_emptiness(fs), Ok(E::Forwarder(0)));
        agrees(fe, &session, fs, "c22");
    });
}
