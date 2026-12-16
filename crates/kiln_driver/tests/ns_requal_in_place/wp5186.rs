//! Empty namespace guards paired with projected using-directives.

use kiln_driver::{AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible};
use kiln_source::Loc;

use super::member::clang;
use super::*;

fn at(fe: &FrontEnd<'_, '_>, source: &str, text: &str) -> Loc {
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(source.rfind(text).unwrap()).unwrap())
}

fn expr(fe: &FrontEnd<'_, '_>, source: &str, text: &str) -> WrittenRefId {
    let loc = at(fe, source, text);
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, row)| (row.role == RefRole::Expr && row.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing expression row at {text}"))
}

#[test]
fn guarded_pair_nominates_a_later_subnamespace() {
    const KEEP: &str = "namespace legacy {
      inline int dep_anchor() { return 11; }
      namespace sys { inline int stays_sys() { return 4; } }
    }";
    const OWN: &str = "#include \"keep.h\"\nnamespace legacy { int owned_fn(); }";
    const SRC: &str = "#include \"lookup.h\"
      using namespace legacy;
      using namespace sys;
      namespace legacy { int owned_fn() { return 1; } namespace sys { int moving_sys() { return 2; } } }
      int user() { return owned_fn() + stays_sys() + moving_sys(); }
      int independent() { return ::legacy::dep_anchor(); }
    ";
    let sources = Sources::new(OWN, SRC);
    std::fs::write(sources.0.join("keep.h"), KEEP).unwrap();
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = ast.symbols().intern("acme");
            let path = [root, ast.symbols().intern("sys")];
            let openings = [opening(fe, "lookup.h", "legacy"), opening(fe, "main.cpp", "legacy")];
            let segments = openings.map(|opening| OpeningWrapSegment {
                opening,
                start: None,
                end: None,
                side: SplitSide::Moved,
            });
            let directive = AddedUsingDirective {
                at: at(fe, SRC, "namespace legacy"),
                written: &path,
                rooted: true,
                target: &path,
                guard: true,
                at_boundary: None,
            };
            let retained = |add: AddedUsingDirective<'_>| {
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &openings,
                    root,
                    &[add],
                )
                .unwrap()
            };
            let rejected = retained(AddedUsingDirective { guard: false, ..directive });
            let kept = expr(fe, SRC, "stays_sys()");
            let moved = expr(fe, SRC, "moving_sys()");
            let independent = expr(fe, SRC, "dep_anchor()");
            let tu = NsRef::Real(ast.tu);
            assert_eq!(
                rejected.added_directive_nomination(0),
                Err(RequalReason::DirectiveNomination)
            );
            assert_eq!(respell_admissible(&rejected, independent, 0, tu, false), Ok(vec![]));
            assert_eq!(
                respell_admissible(&rejected, moved, 0, tu, false),
                Err(RequalReason::DirectiveNomination)
            );
            let whole = retained(directive);
            let split = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &openings,
                &segments,
                root,
                &[directive],
            )
            .unwrap();
            for session in [&whole, &split] {
                assert_eq!(
                    session.added_directive_nomination(0),
                    session.projected_ref_owner(moved)
                );
                assert!(session.added_directive_nomination(0).is_ok());
                for row in [kept, moved] {
                    assert_eq!(respell_admissible(session, row, 0, tu, false), Ok(vec![]));
                }
            }
        });

        let edited = Sources::new(&OWN.replace("namespace legacy {", "namespace acme {"), SRC);
        std::fs::write(edited.0.join("keep.h"), KEEP).unwrap();
        let program = SRC
            .replace("namespace legacy {", "namespace acme {")
            .replace("return owned_fn()", "return acme::owned_fn()")
            + "\nint main() { return user() != 7 || independent() != 11; }\n";
        let unguarded = program
            .replace("using namespace sys;", "using namespace sys; using namespace ::acme::sys;");
        clang(&edited, compat, &unguarded, Some("no namespace named 'sys'"));
        let guarded = unguarded.replace(
            "using namespace ::acme::sys;",
            "namespace acme { namespace sys {} } using namespace ::acme::sys;",
        );
        clang(&edited, compat, &guarded, None);
    }
}

#[test]
fn a_guard_opens_absent_ancestors_and_only_reaches_later_sites() {
    const SRC: &str = "
      namespace fixed { inline int value() { return 3; } }
      namespace legacy { namespace route { inline int value() { return 9; } } }
      using namespace fixed;
      int before() { return value(); }
      int after() { return value(); }
    ";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = ast.symbols().intern("mason");
            let route = ast.symbols().intern("route");
            let target = [root, route];
            let original = opening(fe, "main.cpp", "legacy");
            let late_opening = "namespace legacy";
            let guard = AddedUsingDirective {
                at: at(fe, SRC, late_opening),
                written: &target,
                rooted: true,
                target: &target,
                guard: true,
                at_boundary: None,
            };
            let session = |added: &[AddedUsingDirective<'_>]| {
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[original],
                    root,
                    added,
                )
                .unwrap()
            };
            assert!(session(&[guard]).added_directive_nomination(0).is_ok());
            let after_use = AddedUsingDirective { at: at(fe, SRC, "int after"), ..guard };
            let prior = AddedUsingDirective { guard: false, ..guard };
            let ordered = session(&[after_use, prior]);
            assert!(ordered.added_directive_nomination(0).is_ok());
            assert_eq!(
                ordered.added_directive_nomination(1),
                Err(RequalReason::DirectiveNomination)
            );
            let wrong = [root, ast.symbols().intern("wrong")];
            let unknown = session(&[AddedUsingDirective { target: &wrong, ..guard }]);
            assert_eq!(unknown.added_directive_nomination(0), Err(RequalReason::DirectiveGuard));

            let later = session(&[after_use]);
            let offset = at(fe, SRC, "int before");
            let value = ast
                .written_refs
                .iter()
                .find_map(|(id, row)| {
                    (row.role == RefRole::Expr
                        && row.range.lo > offset
                        && row.range.lo < after_use.at)
                        .then_some(id)
                })
                .unwrap();
            assert_eq!(
                respell_admissible(&later, value, 0, NsRef::Real(ast.tu), false),
                Ok(vec![])
            );
            let value = expr(fe, SRC, "value();");
            assert_eq!(
                respell_admissible(&later, value, 0, NsRef::Real(ast.tu), false),
                Err(RequalReason::QualifierUnstable)
            );
        });

        let edited = SRC.replace("namespace legacy", "namespace mason")
            + "\nint main() { return before() != 3 || after() != 3; }\n";
        let guard = "namespace mason { namespace route {} } using namespace ::mason::route;";
        let guarded = edited.replace(
            "namespace mason { namespace route { inline",
            &format!("{guard}\nnamespace mason {{ namespace route {{ inline"),
        );
        clang(&sources, compat, &guarded, Some("ambiguous"));
        clang(&sources, compat, &guarded.replace("return value()", "return fixed::value()"), None);
        clang(
            &sources,
            compat,
            &guarded.replace("namespace mason { namespace route {} } ", ""),
            Some("no member named 'mason'"),
        );
        let later = edited.replace("int after()", &format!("{guard}\nint after()"));
        clang(&sources, compat, &later, Some("ambiguous"));
        clang(
            &sources,
            compat,
            &later.replace("int after() { return value()", "int after() { return fixed::value()"),
            None,
        );
    }
}

#[test]
fn an_added_nomination_cannot_rely_on_a_dangling_written_directive() {
    const SRC: &str = "
      namespace legacy { namespace route { inline int moving() { return 7; } } }
      #ifdef BLOCKED
      #define mason unavailable
      #endif
      using namespace legacy;
      #undef mason
      int user() { return route::moving(); }
    ";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        for blocked in [false, true] {
            let args = if blocked { &["-std=c++20", "-DBLOCKED"][..] } else { &["-std=c++20"][..] };
            sources.check_with_args(compat, args, |fe| {
                let ast = fe.ast;
                let mason = ast.symbols().intern("mason");
                let route = ast.symbols().intern("route");
                let added = AddedUsingDirective {
                    at: at(fe, SRC, "int user"),
                    written: &[route],
                    rooted: false,
                    target: &[mason, route],
                    guard: true,
                    at_boundary: None,
                };
                let session = RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[opening(fe, "main.cpp", "legacy")],
                    mason,
                    &[added],
                )
                .unwrap();
                if blocked {
                    assert_eq!(
                        session.added_directive_nomination(0),
                        Err(RequalReason::DirectiveNomination)
                    );
                } else {
                    assert!(session.added_directive_nomination(0).is_ok());
                }
            });
        }
        let guarded = SRC
            .replace("namespace legacy {", "namespace mason {")
            .replace("using namespace legacy;", "using namespace ::mason;")
            .replace(
                "int user()",
                "namespace mason { namespace route {} }\nusing namespace route;\nint user()",
            )
            + "\nint main() { return user() != 7; }\n";
        clang(&sources, compat, &guarded, None);
        clang(
            &sources,
            compat,
            &format!("#define BLOCKED\n{guarded}"),
            Some("no namespace named 'route'"),
        );
    }
}

#[test]
fn an_early_guard_establishes_the_target_of_an_omitted_inline_reopening() {
    const SRC: &str = "
      namespace legacy { inline namespace v1 {} }
      namespace legacy { inline namespace v1 { namespace sys {} } }
      namespace legacy { namespace sys { int moving() { return 7; } } }
      int main() { return legacy::v1::sys::moving() != 7; }
    ";
    const MOVED: &str = "namespace legacy { namespace sys";
    const GUARD: &str =
        "namespace acme { namespace v1 { namespace sys {} } }\nusing namespace ::acme::v1::sys;\n";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let legacy = ast.symbols().intern("legacy");
            let acme = ast.symbols().intern("acme");
            let path = [acme, ast.symbols().intern("v1"), ast.symbols().intern("sys")];
            let openings: Vec<_> = ast
                .namespace_defs()
                .filter(|d| {
                    d.parent == ast.tu && ast.decls.get(d.decl).name().as_ident() == Some(legacy)
                })
                .map(|d| d.decl)
                .collect();
            let [inline_parent, _, reopening] = openings.try_into().unwrap();
            let selected = [inline_parent, reopening];
            let guard = AddedUsingDirective {
                at: at(fe, SRC, MOVED),
                written: &path,
                rooted: true,
                target: &path,
                guard: true,
                at_boundary: None,
            };
            let session = |added: &[AddedUsingDirective<'_>]| {
                RequalSession::with_retained_openings(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &selected,
                    acme,
                    added,
                )
            };
            assert!(session(&[]).is_err());
            assert!(
                session(&[AddedUsingDirective { at: at(fe, SRC, "int main"), ..guard }]).is_err()
            );
            assert!(session(&[guard]).unwrap().added_directive_nomination(0).is_ok());
        });

        let edited = SRC
            .replace(
                "namespace legacy { inline namespace v1 {} }",
                "namespace acme { inline namespace v1 {} }",
            )
            .replace(MOVED, "namespace acme { namespace sys")
            .replace("return legacy::v1::sys", "return acme::v1::sys");
        let early = edited.replace(
            "namespace acme { namespace sys",
            &format!("{GUARD}namespace acme {{ namespace sys"),
        );
        clang(&sources, compat, &early, None);
        let late = edited.replace("int main()", &format!("{GUARD}int main()"));
        clang(&sources, compat, &late, Some("no member named 'moving'"));
    }
}

#[test]
fn a_macro_in_a_guard_refuses_only_that_addition() {
    const SRC: &str = "
      namespace legacy { namespace route { int n = 7; } }
      #define route redirected
      int first;
      #undef route
      int second;
    ";
    let sources = Sources::new("", SRC);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let root = ast.symbols().intern("mason");
            let path = [root, ast.symbols().intern("route")];
            let guard = |at| AddedUsingDirective {
                at,
                written: &path,
                rooted: true,
                target: &path,
                guard: true,
                at_boundary: None,
            };
            let session = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening(fe, "main.cpp", "legacy")],
                root,
                &[guard(at(fe, SRC, "int first")), guard(at(fe, SRC, "int second"))],
            )
            .unwrap();
            assert_eq!(session.added_directive_nomination(0), Err(RequalReason::DirectiveGuard));
            assert!(session.added_directive_nomination(1).is_ok());
        });
        let edited = SRC.replace("namespace legacy", "namespace mason");
        let decl = "namespace mason { namespace route {} } using namespace ::mason::route;";
        let valid =
            edited.replace("int second;", &format!("{decl} int main() {{ return n != 7; }}"));
        clang(&sources, compat, &valid, None);
        let wrong = edited
            .replace("int first;", &format!("{decl} int first;"))
            .replace("int second;", "int main() { return n != 7; }");
        clang(&sources, compat, &wrong, Some("undeclared identifier 'n'"));
    }
}
