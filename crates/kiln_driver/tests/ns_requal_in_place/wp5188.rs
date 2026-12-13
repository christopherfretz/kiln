//! WP-5188: a kept directive follows the namespace its written path finds
//! after the split ([namespace.udir], [basic.lookup.unqual], [basic.lookup.qual]).

use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;

use super::member::{clang, clang_units};
use super::*;

fn at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.find(needle).unwrap()).unwrap())
}

fn written_row(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, role: RefRole) -> WrittenRefId {
    let loc = at(fe, source, needle);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == role && row.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing {role:?} row for {needle}"))
}

fn kept(fe: &FrontEnd<'_, '_>, source: &str, nominee: &str) -> DeclId {
    let row = written_row(fe, source, nominee, RefRole::UsingDirective);
    fe.ast.written_refs.get(row).enclosing.unwrap()
}

fn sessions<'a>(
    fe: &'a FrontEnd<'_, '_>,
    moved: DeclId,
    added: &'a [AddedUsingDirective<'a>],
    kept: &'a [DeclId],
) -> impl Iterator<Item = Result<RequalSession<'a, 'static>, RequalReason>> {
    let (ast, sm, pp) = (fe.ast, fe.sm, fe.pp.record().unwrap());
    let acme = ast.symbols().intern("acme");
    let segments =
        [OpeningWrapSegment { opening: moved, start: None, end: None, side: SplitSide::Moved }];
    [false, true].into_iter().map(move |segmented| {
        if segmented {
            RequalSession::with_split_segments_and_kept_directives(
                ast,
                sm,
                pp,
                &[moved],
                &segments,
                acme,
                added,
                kept,
            )
            .map_err(|refusal| refusal.reason)
        } else {
            RequalSession::with_retained_openings_and_kept_directives(
                ast,
                sm,
                pp,
                &[moved],
                acme,
                added,
                kept,
            )
        }
    })
}

const ORIGINAL: &str = "namespace legacy { inline int g() { return 1; } }
using namespace legacy;
int w() { return g(); }
int u();
int main() { return w() != 1 || u() != 7; }
";

const PEER: &str = "namespace acme { inline int e() { return 6; } }
namespace legacy { inline int f() { return 1; } }
int u() { return legacy::f() + acme::e(); }
";

#[test]
fn kept_directive_cannot_nominate_the_gone_namespace() {
    let sources = Sources::new("", ORIGINAL);
    let peer = sources.0.join("peer.cpp");
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let moved = opening(fe, "main.cpp", "legacy");
            let nomination = written_row(fe, ORIGINAL, "legacy;", RefRole::UsingDirective);
            let directive = fe.ast.written_refs.get(nomination).enclosing.unwrap();
            let call = written_row(fe, ORIGINAL, "g();", RefRole::Expr);
            let tu = NsRef::Real(fe.ast.tu);
            for session in sessions(fe, moved, &[], &[directive]) {
                let session = session.unwrap();
                assert_eq!(
                    respell_admissible(&session, nomination, 0, tu, false),
                    Err(RequalReason::KeptDirectiveNomination(directive)),
                    "c{compat}"
                );
                assert_eq!(
                    respell_admissible(&session, call, 0, tu, false),
                    Err(RequalReason::KeptDirectiveNomination(directive)),
                    "c{compat}"
                );
            }
            for session in sessions(fe, moved, &[], &[]) {
                let session = session.unwrap();
                assert_eq!(respell_admissible(&session, call, 0, tu, false).unwrap(), []);
            }
        });
        std::fs::write(&peer, PEER).unwrap();
        clang_units(&sources, compat, ORIGINAL, &["peer.cpp"], None);
        let edited = ORIGINAL.replacen("namespace legacy {", "namespace acme {", 1);
        std::fs::write(&peer, PEER.replace("legacy", "acme")).unwrap();
        clang_units(&sources, compat, &edited, &["peer.cpp"], Some("expected namespace name"));
        let retargeted = edited.replace("using namespace legacy;", "using namespace acme;");
        clang_units(&sources, compat, &retargeted, &["peer.cpp"], None);
    }
}

#[test]
fn kept_qualified_path_follows_nested_inline_namespace() {
    let header = "namespace legacy { inline namespace impl {
        namespace kept { inline int h() { return 5; } }
    } }
";
    let src = "#include \"lookup.h\"
namespace legacy { inline namespace impl {
    namespace kept { inline int g() { return 11; } }
} }
extern \"C\" { using namespace legacy::kept; }
int main() { return h() + g() != 16; }
";
    let sources = Sources::new(header, src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let moved = opening(fe, "main.cpp", "legacy");
            let directive = kept(fe, src, "kept;");
            let h = written_row(fe, src, "h() +", RefRole::Expr);
            let g = written_row(fe, src, "g() !=", RefRole::Expr);
            let tu = NsRef::Real(fe.ast.tu);
            for session in sessions(fe, moved, &[], &[directive]) {
                let session = session.unwrap();
                assert_eq!(respell_admissible(&session, h, 0, tu, false).unwrap(), [], "c{compat}");
                assert_eq!(
                    respell_admissible(&session, g, 0, tu, false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat}"
                );
            }
        });
        clang(&sources, compat, src, None);
        let edited = src.replacen("namespace legacy {", "namespace acme {", 1);
        clang(&sources, compat, &edited, Some("use of undeclared identifier 'g'"));
        clang(&sources, compat, &edited.replace("g() !=", "::acme::kept::g() !="), None);
    }
}

#[test]
fn kept_nested_nomination_refuses_when_its_qualifier_moves() {
    let src = "namespace legacy { inline namespace api {
        namespace nested { inline int f() { return 13; } }
    } }
using namespace ::legacy::nested;
int main() { return f() != 13; }
";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let moved = opening(fe, "main.cpp", "legacy");
            let directive = kept(fe, src, "nested;");
            let call = written_row(fe, src, "f() !=", RefRole::Expr);
            let tu = NsRef::Real(fe.ast.tu);
            for session in sessions(fe, moved, &[], &[directive]) {
                let session = session.unwrap();
                assert_eq!(
                    respell_admissible(&session, call, 0, tu, false),
                    Err(RequalReason::KeptDirectiveNomination(directive)),
                    "c{compat}"
                );
            }
        });
        clang(&sources, compat, src, None);
        let edited = src.replacen("namespace legacy {", "namespace acme {", 1);
        clang(&sources, compat, &edited, Some("'legacy' in the global namespace"));
        clang(&sources, compat, &edited.replace("::legacy::nested", "::acme::nested"), None);
    }
}

#[test]
fn kept_directive_rebinds_and_validates_the_following_insertion() {
    let header = "namespace legacy { int keep; }\n";
    let src = "#include \"lookup.h\"
namespace legacy {
    namespace item { inline int g() { return 17; } }
    namespace decoy::item {
        inline int g() { return 29; }
        namespace inner { int value; }
    }
}
using namespace legacy;
using namespace item;
int main() { return g() != 17; }
";
    let sources = Sources::new(header, src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let moved = opening(fe, "main.cpp", "legacy");
            let nomination = written_row(fe, src, "item;", RefRole::UsingDirective);
            let directive = ast.written_refs.get(nomination).enclosing.unwrap();
            let call = written_row(fe, src, "g() !=", RefRole::Expr);
            let syms = |s| ast.symbols().intern(s);
            let decoy = [syms("acme"), syms("decoy")];
            let inner = [syms("acme"), syms("decoy"), syms("item"), syms("inner")];
            let added = [
                AddedUsingDirective {
                    at: at(fe, src, "using namespace item;"),
                    written: &decoy,
                    rooted: true,
                    target: &decoy,
                    at_boundary: None,
                },
                AddedUsingDirective {
                    at: at(fe, src, "int main()"),
                    written: &inner[3..],
                    rooted: false,
                    target: &inner,
                    at_boundary: None,
                },
            ];
            for session in sessions(fe, moved, &added, &[directive]) {
                let session = session.unwrap();
                assert!(
                    respell_admissible_projected(&session, nomination, 1, true).is_err(),
                    "the new binding does not certify a rewrite of the kept directive"
                );
                assert_eq!(
                    respell_admissible(&session, call, 0, NsRef::Real(ast.tu), false),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat}"
                );
            }
        });
        clang(&sources, compat, src, None);
        let edited = src
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace(
                "using namespace item;",
                "using namespace ::acme::decoy;\nusing namespace item;",
            )
            .replace("int main()", "using namespace inner;\nint main()");
        clang(&sources, compat, &edited.replace("!= 17", "!= 29"), None);
    }
}

#[test]
fn added_directive_cannot_rely_on_an_unreadable_kept_directive() {
    let src = "namespace legacy { namespace inner { inline int g() { return 1; } } }
using namespace legacy;
int main() { return 0; }
";
    let sources = Sources::new("", src);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let moved = opening(fe, "main.cpp", "legacy");
            let directive = kept(fe, src, "legacy;");
            let syms = fe.ast.symbols();
            let target = [syms.intern("acme"), syms.intern("inner")];
            let added = [AddedUsingDirective {
                at: at(fe, src, "int main()"),
                written: &target[1..],
                rooted: false,
                target: &target,
                at_boundary: None,
            }];
            for session in sessions(fe, moved, &added, &[directive]) {
                assert_eq!(session.unwrap_err(), RequalReason::DirectiveNomination, "c{compat}");
            }
            // The implicit rewrite retargets the earlier directive to acme.
            for session in sessions(fe, moved, &added, &[]) {
                assert!(session.is_ok(), "c{compat}: {session:?}");
            }
        });
        clang(&sources, compat, src, None);
        let edited = src
            .replacen("namespace legacy {", "namespace acme {", 1)
            .replace("int main()", "using namespace inner;\nint main()");
        clang(&sources, compat, &edited, Some(":2:17: error: expected namespace name"));
        clang(
            &sources,
            compat,
            &edited.replace("using namespace legacy;", "using namespace acme;"),
            None,
        );
    }
}
