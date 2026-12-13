//! Definition-time ordinary lookup of dependent operators ([temp.dep.candidate],
//! [over.match.oper]/3.2, [namespace.udir]/2). Reduced from downstream code.

use kiln_ast::decl::DeclKind;
use kiln_ast::names::{DeclName, OverloadedOperator as Op};
use kiln_ast::ns_lookup::SplitDirectiveStep;
use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, certify_dependent_operator, respell_admissible,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

use RequalReason as R;

const LOOKUP: &str = "namespace legacy { struct Anchor {}; }\n\
namespace legacy { struct Big {}; constexpr bool operator==(unsigned long, const Big &) { return true; } }\n";

fn at(fe: &FrontEnd<'_, '_>, source: &str, needle: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.find(needle).unwrap()).unwrap())
}

fn directive_site(fe: &FrontEnd<'_, '_>, filename: &str) -> Loc {
    let ast = fe.ast;
    let directive = ast.decls.ids().find(|&id| {
        let decl = ast.decls.get(id);
        decl.kind() == DeclKind::UsingDirective
            && fe.sm.offset_of(decl.loc()).is_some_and(|(file, _)| {
                Path::new(fe.sm.file_name(file)).file_name().is_some_and(|name| name == filename)
            })
    }).unwrap();
    ast.decl_extents.get(directive).unwrap().semi().unwrap().hi
}

fn operator_row(fe: &FrontEnd<'_, '_>, name: Op) -> WrittenRefId {
    let refs = &fe.ast.written_refs;
    let mut rows = refs.iter().filter(|(id, row)| {
        row.role == RefRole::Operator
            && refs.search(*id).is_some_and(|search| search.per_instantiation() && search.op == name)
            && refs.found_at_definition(*id).is_some_and(|set| !set.is_empty())
    });
    let (row, _) = rows.next().unwrap();
    assert!(rows.next().is_none());
    row
}

fn sessions<'a>(
    fe: &'a FrontEnd<'_, '_>,
    moved: DeclId,
    root: Symbol,
    added: &[AddedUsingDirective<'_>],
) -> [RequalSession<'a, 'static>; 2] {
    let (ast, sm, pp) = (fe.ast, fe.sm, fe.pp.record().unwrap());
    let segments =
        [OpeningWrapSegment { opening: moved, start: None, end: None, side: SplitSide::Moved }];
    [
        RequalSession::with_retained_openings(ast, sm, pp, &[moved], root, added).unwrap(),
        RequalSession::with_split_segments(ast, sm, pp, &[moved], &segments, root, added).unwrap(),
    ]
}

fn addition(at: Loc, target: &[Symbol]) -> AddedUsingDirective<'_> {
    AddedUsingDirective { at, written: target, rooted: true, target, at_boundary: None }
}

struct Case<'a> {
    operators: &'a str,
    definition: &'a str,
    call: &'a str,
    names: &'a [Op],
}

fn check_case(case: &Case<'_>) {
    let header = format!("namespace legacy {{ struct Big {{}}; {} }}\n", case.operators);
    let main = format!(
        "#include \"lookup.h\"\nnamespace legacy {{ struct Anchor {{}}; }}\n\
         using namespace legacy;\n{}\nint tail;\nint main() {{ return !({}); }}\n",
        case.definition, case.call,
    );
    let sources = Sources::new(&header, &main);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = ast.symbols().intern("acme");
            let moved = opening(fe, "lookup.h", "legacy");
            let id = operator_row(fe, case.names[0]);
            let early = directive_site(fe, "main.cpp");
            let late = at(fe, &main, "int tail;");
            let target = [root];
            for session in sessions(fe, moved, root, &[addition(early, &target)]) {
                let proof = certify_dependent_operator(&session, id).unwrap();
                assert_eq!(proof.names, case.names);
                assert_eq!(proof.candidates.len(), 1);
                let candidate = &proof.candidates[0];
                assert_eq!(ast.decls.get(candidate.decl).name(), DeclName::operator(*case.names.last().unwrap()));
                assert!(matches!(
                    candidate.path.as_slice(),
                    [SplitDirectiveStep::Added { input: 0, at, .. }] if *at == early
                ));
                assert_eq!(session.projected_ref_owner(id), Err(R::DependentName));
                assert_eq!(respell_admissible(&session, id, 0, NsRef::Real(ast.tu), false),
                    Err(R::DependentName));
            }
            for session in sessions(fe, moved, root, &[addition(late, &target)])
                .into_iter().chain(sessions(fe, moved, root, &[]))
            {
                assert_eq!(certify_dependent_operator(&session, id), Err(R::OperatorCandidateSetChanged));
            }
        });
        clang(&sources, compat, &main, None);
        std::fs::write(sources.0.join("lookup.h"), header.replace("namespace legacy", "namespace acme")).unwrap();
        for marker in ["using namespace legacy;", "int tail;"] {
            let edited = main.replace(marker, &format!("{marker}\nusing namespace ::acme;"));
            clang(&sources, compat, &edited, None);
        }
        std::fs::write(sources.0.join("lookup.h"), &header).unwrap();
    }
}

#[test]
fn paired_directive_preserves_the_definition_set() {
    for case in [
        Case {
            operators: "constexpr bool operator==(unsigned long, const Big &) { return true; }",
            definition: "template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }",
            call: "fits(1UL)",
            names: &[Op::EqualEqual],
        },
        Case {
            operators: "constexpr int operator-(Big) { return 17; }",
            definition: "template<class T> int fits(T n) { return -n; }",
            call: "fits(1) == -1",
            names: &[Op::Minus],
        },
        Case {
            operators: "constexpr Big &operator+=(Big &n, unsigned long) { return n; }",
            definition: "template<class T> int fits(T n) { n += 1UL; return n; }",
            call: "fits(1) == 2",
            names: &[Op::PlusEqual],
        },
        Case {
            operators: "constexpr bool operator==(unsigned long, const Big &) { return false; }",
            definition: "template<class T> bool fits(T n) { return n != static_cast<unsigned>(n+1); }",
            call: "fits(1UL)",
            names: &[Op::ExclaimEqual, Op::EqualEqual],
        },
        Case {
            operators: "constexpr int operator<=>(unsigned long, const Big &) { return -1; }",
            definition: "template<class T> bool fits(T n) { return n < static_cast<unsigned>(n+1); }",
            call: "fits(1UL)",
            names: &[Op::Less, Op::Spaceship],
        },
        Case {
            operators: "constexpr bool operator==(unsigned long, const Big &) { return true; }",
            definition: "template<class T> struct Fits { \
                bool operator==(const Fits &) const { return false; } \
                bool check(T n) const { return n == static_cast<unsigned>(n); } };",
            call: "Fits<unsigned long>{}.check(1UL)",
            names: &[Op::EqualEqual],
        },
    ] {
        check_case(&case);
    }
}

#[test]
fn compares_all_names_and_candidates() {
    let header = "namespace legacy { struct Big {}; \
        constexpr bool operator==(unsigned long, const Big &) { return true; } \
        namespace more { struct Extra {}; \
        constexpr bool operator!=(unsigned long, const Extra &) { return true; } } }\n";
    let main = "#include \"lookup.h\"\n\
namespace legacy { struct Anchor {}; }\n\
namespace other { struct Other {}; constexpr bool operator==(unsigned long, const Other &) { return true; } }\n\
using namespace legacy;\nusing namespace other;\n\
template<class T> bool fits(T n) { return n != static_cast<unsigned>(n+1); }\n\
int main() { return !fits(1UL); }\n";
    let sources = Sources::new(header, main);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = ast.symbols().intern("acme");
            let moved = opening(fe, "lookup.h", "legacy");
            let pair_site = at(fe, main, "template<class T>");
            let target = [root];
            let gained = [root, ast.symbols().intern("more")];
            let pair = addition(pair_site, &target);
            let id = operator_row(fe, Op::ExclaimEqual);
            for session in sessions(fe, moved, root, &[pair]) {
                let proof = certify_dependent_operator(&session, id).unwrap();
                assert_eq!(proof.names, [Op::ExclaimEqual, Op::EqualEqual]);
                assert_eq!(proof.candidates.len(), 2);
                assert_eq!(proof.candidates.iter().filter(|c| matches!(
                    c.path.as_slice(),
                    [SplitDirectiveStep::Added { .. }]
                )).count(), 1);
                assert_eq!(proof.candidates.iter().filter(|c| matches!(
                    c.path.as_slice(),
                    [SplitDirectiveStep::Written(_)]
                )).count(), 1);
            }
            for session in sessions(fe, moved, root, &[pair, addition(pair_site, &gained)]) {
                assert_eq!(certify_dependent_operator(&session, id), Err(R::OperatorCandidateSetChanged));
            }
        });
        clang(&sources, compat, main, None);
        std::fs::write(sources.0.join("lookup.h"), header.replace("namespace legacy", "namespace acme")).unwrap();
        for extra in ["", "using namespace ::acme::more;\n"] {
            let edited = main.replace(
                "template<class T>",
                &format!("using namespace ::acme;\n{extra}template<class T>"),
            );
            clang(&sources, compat, &edited, None);
        }
        std::fs::write(sources.0.join("lookup.h"), header).unwrap();
    }
}

#[test]
fn the_pair_must_precede_lookup_in_each_observer() {
    let definition = "template<class T> bool fits(T n) { return n == static_cast<unsigned>(n); }\n";
    for early in [true, false] {
        let before = if early { "route.h" } else { "fixed.h" };
        let after = if early { "fixed.h" } else { "route.h" };
        let main = format!(
            "#include \"lookup.h\"\n#include \"{before}\"\n#include \"template.h\"\n\
             #include \"{after}\"\nint main() {{ return !fits(1UL); }}\n"
        );
        let sources = Sources::new(LOOKUP, &main);
        let write = |name, contents: &str| std::fs::write(sources.0.join(name), contents).unwrap();
        write("fixed.h", "using namespace legacy;\n");
        write("template.h", definition);
        for compat in ["19", "22"] {
            write("route.h", "using namespace legacy;\n");
            sources.check(compat, |fe| {
                let root = fe.ast.symbols().intern("acme");
                let id = operator_row(fe, Op::EqualEqual);
                let target = [root];
                let site = directive_site(fe, "route.h");
                let moving = fe.ast.written_refs.found_at_definition(id).unwrap().decls[0].decl;
                let moved = fe.ast.decls.lexical_ctx(moving).unwrap();
                assert!(fe.ast.namespace_def(moved).is_some());
                for session in sessions(fe, moved, root, &[addition(site, &target)]) {
                    let proof = certify_dependent_operator(&session, id);
                    if early {
                        assert!(matches!(proof.unwrap().candidates[0].path.as_slice(),
                            [SplitDirectiveStep::Added { at, .. }] if *at == site));
                    } else {
                        assert_eq!(proof, Err(R::OperatorCandidateSetChanged));
                    }
                }
            });
            clang(&sources, compat, &main, None);
            write("lookup.h", &LOOKUP.replace("namespace legacy { struct Big", "namespace acme { struct Big"));
            write("route.h", "using namespace legacy;\nusing namespace ::acme;\n");
            clang(&sources, compat, &main, None);
            write("lookup.h", LOOKUP);
        }
    }
}
