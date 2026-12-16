//! WP-5160: a written using-directive whose nominee the split divides keeps
//! nominating the retained part of that nominee, and the client respells it.
//! The moved part is nominated only by a directive the client adds.
//! [namespace.udir], [namespace.qual], [basic.lookup.unqual].

use kiln_driver::{
    AddedUsingDirective, OpeningWrapSegment, SplitSide, respell_admissible,
    respell_admissible_projected,
};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

/// Skips a column of [`Row`].
const ANY: &str = "";

/// A queried row: the needle in `main.cpp` that starts it, then the answers
/// for the spelling as written, for the qualifier replaced by the projected
/// owner (unrooted, rooted), and for the whole nomination replaced (rooted).
type Row<'a> = (&'a str, [&'a str; 4]);

struct Case<'a> {
    label: &'a str,
    files: &'a [(&'a str, &'a str)],
    /// The moved openings: file, namespace name, index among the openings of
    /// that name in the file.
    moved: &'a [(&'a str, &'a str, usize)],
    /// The added directives: needle in `main.cpp`, rooted nominee path.
    added: &'a [(&'a str, &'a [&'a str])],
    rows: &'a [Row<'a>],
}

fn files(list: &[(&str, &str)]) -> Sources {
    let sources = Sources::new("", "");
    for (name, text) in list {
        let path = sources.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    sources
}

fn at(fe: &FrontEnd<'_, '_>, src: &str, needle: &str) -> Loc {
    let offset = src.find(needle).unwrap_or_else(|| panic!("missing {needle}"));
    fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap())
}

fn nth_opening(fe: &FrontEnd<'_, '_>, file: &str, name: &str, nth: usize) -> DeclId {
    let ast = fe.ast;
    ast.namespace_defs()
        .filter(|n| {
            let Some((id, _)) = fe.sm.offset_of(n.namespace_kw) else { return false };
            Path::new(fe.sm.file_name(id)).file_name().is_some_and(|f| f == file)
                && ast
                    .decls
                    .get(n.decl)
                    .name()
                    .as_ident()
                    .is_some_and(|s| ast.symbols().as_str(s) == name)
        })
        .nth(nth)
        .unwrap_or_else(|| panic!("missing {name} opening {nth} in {file}"))
        .decl
}

fn show(fe: &FrontEnd<'_, '_>, answer: Result<Vec<Symbol>, RequalReason>) -> String {
    match answer {
        Ok(path) => {
            let names: Vec<_> = path.iter().map(|s| s.as_str(fe.ast.symbols())).collect();
            format!("Ok({})", names.join("::"))
        }
        Err(reason) => format!("{reason:?}"),
    }
}

/// Checks `rows` against `session`: each needle starts exactly one row.
fn check_rows(
    fe: &FrontEnd<'_, '_>,
    session: &RequalSession<'_, '_>,
    main: &str,
    rows: &[Row<'_>],
    ctx: &str,
) {
    let refs = &fe.ast.written_refs;
    for (needle, expected) in rows {
        let here = at(fe, main, needle);
        let found: Vec<_> = refs.iter().filter(|(_, r)| r.range.lo == here).collect();
        let [(id, _)] = found[..] else { panic!("{ctx}: `{needle}` starts {} rows", found.len()) };
        let mut quals = 0u8;
        let mut link = refs.get(id).qualifier.link();
        while let kiln_ast::written_refs::QualLink::Entry(prev) = link {
            quals += 1;
            link = refs.get(prev).qualifier.link();
        }
        let answers = [
            respell_admissible(session, id, 0, NsRef::Real(fe.ast.tu), false),
            respell_admissible_projected(session, id, quals, false),
            respell_admissible_projected(session, id, quals, true),
            respell_admissible_projected(session, id, quals + 1, true),
        ];
        for (column, (answer, want)) in answers.into_iter().zip(expected).enumerate() {
            if *want != ANY {
                assert_eq!(show(fe, answer), *want, "{ctx}: `{needle}` column {column}");
            }
        }
    }
}

fn run(case: &Case<'_>) {
    let main = case.files.iter().find(|(name, _)| *name == "main.cpp").unwrap().1;
    with_session(case, |fe, session, ctx| check_rows(fe, session, main, case.rows, ctx));
}

/// Checks both split constructors at both compatibility levels.
fn with_session(
    case: &Case<'_>,
    check: impl Fn(&FrontEnd<'_, '_>, &RequalSession<'_, '_>, &str) + Sync,
) {
    let sources = files(case.files);
    let main = case.files.iter().find(|(name, _)| *name == "main.cpp").unwrap().1;
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name: &str| ast.symbols().intern(name);
            let openings: Vec<_> = case
                .moved
                .iter()
                .map(|&(file, name, nth)| nth_opening(fe, file, name, nth))
                .collect();
            let paths: Vec<Vec<_>> =
                case.added.iter().map(|(_, path)| path.iter().map(|c| sym(c)).collect()).collect();
            let added: Vec<_> = case
                .added
                .iter()
                .zip(&paths)
                .map(|((needle, _), path)| AddedUsingDirective {
                    at: at(fe, main, needle),
                    written: path,
                    rooted: true,
                    target: path,
                    guard: false,
                    at_boundary: None,
                })
                .collect();
            let pp = fe.pp.record().unwrap();
            let retained = RequalSession::with_retained_openings(
                ast,
                fe.sm,
                pp,
                &openings,
                sym("acme"),
                &added,
            )
            .unwrap_or_else(|refusal| panic!("{} c{compat}: {refusal:?}", case.label));
            check(fe, &retained, &format!("{} c{compat} openings", case.label));

            let segments: Vec<_> = openings
                .iter()
                .map(|&opening| OpeningWrapSegment {
                    opening,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                })
                .collect();
            let segmented = RequalSession::with_split_segments(
                ast,
                fe.sm,
                pp,
                &openings,
                &segments,
                sym("acme"),
                &added,
            )
            .unwrap_or_else(|refusal| panic!("{} c{compat}: {refusal:?}", case.label));
            check(fe, &segmented, &format!("{} c{compat} segments", case.label));
        });
    }
}

/// The only row that starts at `needle` in `main`.
fn row(fe: &FrontEnd<'_, '_>, main: &str, needle: &str) -> WrittenRefId {
    let here = at(fe, main, needle);
    let found: Vec<_> = fe.ast.written_refs.iter().filter(|(_, r)| r.range.lo == here).collect();
    let [(id, _)] = found[..] else { panic!("`{needle}` starts {} rows", found.len()) };
    id
}

/// A single file whose `moved`-th openings of `legacy` move.
fn one(label: &str, main: &str, moved: &[usize], added: &[(&str, &[&str])], rows: &[Row<'_>]) {
    let files = [("main.cpp", main)];
    let moved: Vec<_> = moved.iter().map(|&nth| ("main.cpp", "legacy", nth)).collect();
    run(&Case { label, files: &files, moved: &moved, added, rows });
}

const KEEP_H: &str = "namespace legacy { int dep_anchor(); namespace sys { int stays_sys(); } }\n";
const OWN_H: &str = "#include \"dep/keep.h\"
namespace legacy { int owned_fn(); namespace sys { int moving_sys(); } }
";
const USER: &str = "#include \"own.h\"
using namespace legacy;
using namespace sys;
namespace legacy { int owned_fn(){return 1;} namespace sys { int moving_sys(){return 2;} } }
int user(){ return owned_fn()+dep_anchor()+stays_sys()+moving_sys(); }
";
const USER_FILES: [(&str, &str); 3] =
    [("dep/keep.h", KEEP_H), ("own.h", OWN_H), ("main.cpp", USER)];
const USER_MOVED: [(&str, &str, usize); 2] = [("own.h", "legacy", 0), ("main.cpp", "legacy", 0)];

/// [namespace.udir], [namespace.alias]: the qualifier of a directive that
/// names an alias follows the alias declaration's owning namespace.
#[test]
fn alias_named_directives_keep_the_projected_qualifier_of_the_alias() {
    let header = "namespace legacy::sys { int kept() { return 2; } }\n";
    let main = "#include \"lookup.h\"
namespace legacy { namespace sys { int moved() { return 3; } } }
namespace other::inner { int untouched() { return 1; } }
namespace U = other::inner;
namespace S = legacy::sys;
using namespace U;
using namespace S;
int main() { return untouched() + kept() - 3; }
";
    let sources = [("lookup.h", header), ("main.cpp", main)];
    let addition = [("using namespace U;", &["acme"][..])];
    let rows = [
        ("U;", ["Ok()", "Ok()", "Ok()", "UnsupportedForm"]),
        ("S;", ["Ok()", "Ok()", "Ok()", "UnsupportedForm"]),
    ];
    for (label, added) in
        [("without new root import", &[][..]), ("with new root import", &addition)]
    {
        with_session(
            &Case {
                label,
                files: &sources,
                moved: &[("main.cpp", "legacy", 0)],
                added,
                rows: &rows,
            },
            |fe, session, ctx| {
                check_rows(fe, session, main, &rows, ctx);
                assert!(session.respelled_directives().is_empty(), "{ctx}");
            },
        );
    }

    let edited = files(&sources);
    let moved = main.replace("namespace legacy {", "namespace acme {");
    for rooted in [false, true] {
        let spelling = if rooted {
            moved
                .replace("using namespace U;", "using namespace ::U;")
                .replace("using namespace S;", "using namespace ::S;")
        } else {
            moved.clone()
        };
        let with_added = spelling.replace(
            "namespace S = legacy::sys;",
            "namespace S = legacy::sys;\nusing namespace ::acme;",
        );
        for compat in ["19", "22"] {
            clang(&edited, compat, &spelling, None);
            clang(&edited, compat, &with_added, None);
        }
    }
}

/// [namespace.udir], [namespace.alias]: a moved nominee still allows
/// whole-nomination replacement while qualifier replacement keeps the alias.
#[test]
fn alias_named_directive_to_a_moved_part_can_replace_the_whole_nomination() {
    let source = "namespace legacy {
namespace sys { int moved() { return 3; } }
namespace aliases {
namespace S = sys;
using namespace S;
int get() { return moved(); }
}
}
namespace legacy::sys { int kept() { return 2; } }
int main() { return legacy::aliases::get() + legacy::sys::kept() - 5; }
";
    one(
        "alias names the moved part",
        source,
        &[0],
        &[],
        &[("S;", ["Ok()", "Ok(acme::aliases)", "Ok(acme::aliases)", "Ok(acme::sys)"])],
    );

    let edited = Sources::new("", "");
    let moved = source
        .replace("namespace legacy {", "namespace acme {")
        .replace("legacy::aliases::get()", "acme::aliases::get()");
    for nominee in ["::acme::aliases::S", "::acme::sys"] {
        let program = moved.replace("using namespace S;", &format!("using namespace {nominee};"));
        for compat in ["19", "22"] {
            clang(&edited, compat, &program, None);
        }
    }
}

/// The headline: `using namespace sys;` after `using namespace legacy;`, with
/// `legacy::sys` divided. Once `::acme` is nominated before it, the written
/// `sys` is ambiguous; the rooted retained part is certified, and with the
/// moved part added every name written after it keeps its spelling.
#[test]
fn divided_nominee_respells_to_its_retained_part() {
    let certified: Row<'_> =
        ("sys;", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]);
    let rows = [
        ("legacy;", ["Ok()", "Ok()", "Ok()", ANY]),
        certified,
        ("owned_fn()+", ["Ok()", ANY, "Ok(acme)", ANY]),
        ("dep_anchor()", ["Ok()", ANY, "Ok(legacy)", ANY]),
        ("stays_sys()+", ["Ok()", ANY, "Ok(legacy::sys)", ANY]),
        ("moving_sys(); }", ["Ok()", ANY, "Ok(acme::sys)", ANY]),
    ];
    // The moved part is nominated right after the written directive, or
    // right before it: the added directives resolve by their rooted paths.
    for (label, second) in [("after", "namespace legacy {"), ("before", "using namespace sys")] {
        run(&Case {
            label,
            files: &USER_FILES,
            moved: &USER_MOVED,
            added: &[("using namespace sys", &["acme"]), (second, &["acme", "sys"])],
            rows: &rows,
        });
    }

    let edited = files(&[
        ("dep/keep.h", KEEP_H),
        ("own.h", &OWN_H.replace("namespace legacy", "namespace acme")),
    ]);
    let program = USER.replace("namespace legacy {", "namespace acme {").replace(
        "using namespace sys;",
        "using namespace ::acme;\nusing namespace ::legacy::sys;\nusing namespace ::acme::sys;",
    ) + "namespace legacy { int dep_anchor(){return 3;} namespace sys { int stays_sys(){return 4;} } }\nint main(){ return user() - 10; }\n";
    for compat in ["19", "22"] {
        clang(&edited, compat, &program, None);
        clang(
            &edited,
            compat,
            &program.replace("using namespace ::legacy::sys;", "using namespace sys;"),
            Some("ambiguous"),
        );
        clang(
            &edited,
            compat,
            &program.replace("using namespace ::acme::sys;", ""),
            Some("undeclared identifier 'moving_sys'"),
        );
    }
}

/// The refused twins. Without a directive that nominates the moved part, a
/// name of that part refuses as written; without any added directive, the
/// written `sys` still finds only the retained part and stays as written.
#[test]
fn moved_part_names_need_the_added_directive() {
    run(&Case {
        label: "only the new root added",
        files: &USER_FILES,
        moved: &USER_MOVED,
        added: &[("using namespace sys", &["acme"])],
        rows: &[
            ("sys;", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            ("owned_fn()+", ["Ok()", ANY, ANY, ANY]),
            ("stays_sys()+", ["Ok()", ANY, ANY, ANY]),
            ("moving_sys(); }", ["QualifierUnstable", ANY, "Ok(acme::sys)", ANY]),
        ],
    });
    run(&Case {
        label: "nothing added",
        files: &USER_FILES,
        moved: &USER_MOVED,
        added: &[],
        rows: &[
            ("sys;", ["Ok()", "Ok(legacy)", "Ok(legacy)", "UnsupportedForm"]),
            ("owned_fn()+", ["QualifierUnstable", ANY, "Ok(acme)", ANY]),
            ("stays_sys()+", ["Ok()", ANY, ANY, ANY]),
            ("moving_sys(); }", ["QualifierUnstable", ANY, "Ok(acme::sys)", ANY]),
        ],
    });
}

/// The row of a written directive certifies only a spelling that nominates
/// the part the session reads the directive as nominating, so the rows
/// certified through the directive and the directive's own text agree.
#[test]
fn directive_row_certifies_only_the_part_the_session_reads() {
    let unstable = Err(RequalReason::QualifierUnstable);
    // Read as the retained part: by its text, then by its respelling.
    for added in [&[][..], &[("using namespace sys", &["acme"][..])][..]] {
        let case =
            Case { label: "retained", files: &USER_FILES, moved: &USER_MOVED, added, rows: &[] };
        with_session(&case, |fe, session, ctx| {
            let acme = session.projected_ref_owner(row(fe, USER, "owned_fn()+")).unwrap();
            let legacy = session.projected_ref_owner(row(fe, USER, "dep_anchor()")).unwrap();
            let sys = row(fe, USER, "sys;");
            // The session lists the directive only when it reads it by its
            // respelling: the client must then respell it.
            let listed = if added.is_empty() { vec![] } else { vec![sys] };
            assert_eq!(session.respelled_directives(), listed, "{ctx}");
            assert_eq!(respell_admissible(session, sys, 0, acme, true), unstable, "{ctx}");
            assert!(respell_admissible(session, sys, 0, legacy, true).is_ok(), "{ctx}");
        });
    }
    // Read as the moved part: the directive is written in a moved scope,
    // where its text finds only the moved part.
    let keep = "namespace legacy { int anchor(); namespace sys { int stays_sys(); } }\n";
    let main = "#include \"dep/keep.h\"
namespace legacy { namespace sys { int moving_sys(); } using namespace sys; int user() { return anchor() + moving_sys(); } }
";
    let case = Case {
        label: "moved",
        files: &[("dep/keep.h", keep), ("main.cpp", main)],
        moved: &[("main.cpp", "legacy", 0)],
        added: &[],
        rows: &[("sys; int user", ["Ok()", "Ok(acme)", "Ok(acme)", "Ok(acme::sys)"])],
    };
    run(&case);
    with_session(&case, |fe, session, ctx| {
        let legacy = session.projected_ref_owner(row(fe, main, "anchor() +")).unwrap();
        let sys = row(fe, main, "sys; int user");
        assert_eq!(respell_admissible(session, sys, 0, legacy, true), unstable, "{ctx}");
    });
}

/// A directive inside the old root's tree. The added directive makes the
/// moved part's names visible in the global namespace, not in `legacy`
/// ([namespace.udir]/2), so a name that hid a global one refuses as written.
#[test]
fn directive_inside_the_tree_keeps_the_per_name_check() {
    let main = "constexpr int v(long) { return 1; }
namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int v(double) { return 2; } } }
namespace legacy { namespace other { using namespace sys; constexpr int g() { return v(0L) * 10 + keep(); } } }
";
    let rows = [
        ("sys; constexpr int g", ["Ok()", "Ok(legacy)", "Ok(legacy)", ANY]),
        ("v(0L)", ["QualifierUnstable", ANY, "Ok(acme::sys)", ANY]),
        ("keep(); }", ["Ok()", ANY, ANY, ANY]),
    ];
    one("no directive added", main, &[1], &[], &rows);
    one("moved part added", main, &[1], &[("constexpr int g", &["acme", "sys"])], &rows);
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int v(double)",
            "namespace acme { namespace sys { constexpr int v(double)",
        )
        .replace("constexpr int g", "using namespace ::acme::sys; constexpr int g");
    let qualified = edited.replace("return v(0L)", "return ::acme::sys::v(0L)");
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(
            &sources,
            compat,
            &format!("{edited}\nint main() {{ return legacy::other::g() - 13; }}"),
            None,
        );
        clang(
            &sources,
            compat,
            &format!("{qualified}\nint main() {{ return legacy::other::g() - 23; }}"),
            None,
        );
    }
}

/// Transitive nomination: the divided nominee is nominated inside `hub`, and
/// `hub` at the use. The moved part is added next to the written directive.
#[test]
fn transitive_nomination_through_another_namespace() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
namespace hub { using namespace legacy::sys; /*end*/ }
using namespace hub;
static_assert(keep() + mv() == 5);
";
    let directive: Row<'_> = ("sys; /*end*/", ["Ok()", "Ok(legacy)", "Ok(legacy)", ANY]);
    one(
        "moved part added in hub",
        main,
        &[1],
        &[("}\nusing namespace hub", &["acme", "sys"])],
        &[
            directive,
            ("keep() + mv", ["Ok()", ANY, ANY, ANY]),
            ("mv() == 5", ["Ok()", ANY, ANY, ANY]),
        ],
    );
    one(
        "nothing added",
        main,
        &[1],
        &[],
        &[
            directive,
            ("keep() + mv", ["Ok()", ANY, ANY, ANY]),
            ("mv() == 5", ["QualifierUnstable", ANY, "Ok(acme::sys)", ANY]),
        ],
    );
    let edited = main.replace(
        "namespace legacy { namespace sys { constexpr int mv",
        "namespace acme { namespace sys { constexpr int mv",
    ) + "int main() {}\n";
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, Some("undeclared identifier 'mv'"));
        clang(&sources, compat, &edited.replace("/*end*/", "using namespace ::acme::sys;"), None);
    }
}

/// An inline namespace on the nominee's path: the respelling names it.
#[test]
fn inline_namespace_on_the_path() {
    let main = "namespace legacy { inline namespace v1 { namespace sys { constexpr int keep() { return 3; } } } }
namespace legacy { inline namespace v1 { namespace sys { constexpr int mv() { return 2; } } } }
using namespace legacy;
using namespace sys;
static_assert(keep() + mv() == 5);
";
    one(
        "inline",
        main,
        &[1],
        &[("using namespace sys", &["acme"]), ("static_assert", &["acme", "v1", "sys"])],
        &[
            (
                "sys;",
                ["QualifierUnstable", "Ok(legacy::v1)", "Ok(legacy::v1)", "Ok(legacy::v1::sys)"],
            ),
            ("keep() + mv", ["Ok()", ANY, ANY, ANY]),
            ("mv() == 5", ["Ok()", ANY, ANY, ANY]),
        ],
    );
    let edited = main
        .replace(
            "namespace legacy { inline namespace v1 { namespace sys { constexpr int mv",
            "namespace acme { inline namespace v1 { namespace sys { constexpr int mv",
        )
        .replace("using namespace sys;", "using namespace ::acme;\nusing namespace sys;")
        .replace("static_assert", "using namespace ::acme::v1::sys;\nstatic_assert")
        + "int main() {}\n";
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, Some("ambiguous"));
        for spelling in ["::legacy::v1::sys", "::legacy::sys"] {
            clang(
                &sources,
                compat,
                &edited.replace("using namespace sys;", &format!("using namespace {spelling};")),
                None,
            );
        }
    }
}

/// A nominee that stays whole but is named through a divided namespace is
/// respelled the same way, and a later qualified name through the divided
/// namespace is ambiguous as written.
#[test]
fn names_through_the_divided_namespace() {
    let nested = "namespace legacy { namespace sys { namespace deep { constexpr int keep() { return 3; } } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
using namespace sys::deep;
static_assert(keep() == 3);
";
    one(
        "nominee below the divided namespace",
        nested,
        &[1],
        &[("using namespace sys", &["acme"])],
        &[
            (
                "deep;",
                [
                    "QualifierUnstable",
                    "Ok(legacy::sys)",
                    "Ok(legacy::sys)",
                    "Ok(legacy::sys::deep)",
                ],
            ),
            ("keep() == 3", ["Ok()", ANY, ANY, ANY]),
        ],
    );
    let later = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
using namespace sys;
static_assert(sys::keep() + sys::mv() == 5);
";
    one(
        "later qualified names",
        later,
        &[1],
        &[("using namespace sys", &["acme"]), ("static_assert", &["acme", "sys"])],
        &[
            ("sys;", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            ("sys::keep", ["QualifierUnstable", ANY, ANY, ANY]),
            ("keep() + sys", ["QualifierUnstable", "Ok(legacy::sys)", "Ok(legacy::sys)", ANY]),
            ("mv() == 5", ["QualifierUnstable", "Ok(acme::sys)", "Ok(acme::sys)", ANY]),
        ],
    );
    let edited_nested = nested
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace(
            "using namespace sys::deep;",
            "using namespace ::acme;\nusing namespace sys::deep;",
        )
        + "int main() {}\n";
    let edited_later = later
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace(
            "using namespace sys;",
            "using namespace ::acme;\nusing namespace ::legacy::sys;\nusing namespace ::acme::sys;",
        )
        + "int main() {}\n";
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited_nested, Some("ambiguous"));
        clang(
            &sources,
            compat,
            &edited_nested
                .replace("using namespace sys::deep;", "using namespace ::legacy::sys::deep;"),
            None,
        );
        clang(&sources, compat, &edited_later, Some("ambiguous"));
        clang(
            &sources,
            compat,
            &edited_later
                .replace("sys::keep() + sys::mv()", "::legacy::sys::keep() + ::acme::sys::mv()"),
            None,
        );
    }
}

/// The retained part must exist at the directive. When only the moved part
/// is open there, the written text finds the moved part and the directive
/// nominates it, so the retained part's names refuse as written.
#[test]
fn retained_part_that_opens_later_is_not_nominated() {
    let main = "namespace legacy { }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
using namespace sys;
namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
static_assert(keep() + mv() == 5);
";
    one(
        "later",
        main,
        &[1],
        &[("using namespace sys", &["acme"])],
        &[
            ("sys;", ["Ok()", "Ok(acme)", "Ok(acme)", "Ok(acme::sys)"]),
            ("keep() + mv", ["QualifierUnstable", ANY, "Ok(legacy::sys)", ANY]),
            ("mv() == 5", ["Ok()", ANY, ANY, ANY]),
        ],
    );
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace("using namespace sys;", "using namespace ::acme;\nusing namespace sys;")
        .replace("keep() + mv()", "::legacy::sys::keep() + mv()")
        + "int main() {}\n";
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, None);
        clang(
            &sources,
            compat,
            &edited.replace("using namespace sys;", "using namespace ::legacy::sys;"),
            Some("no namespace named 'sys'"),
        );
    }
}

#[test]
fn argument_dependent_call_follows_its_moved_type() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys {
  struct Arg {};
  constexpr int apply(Arg) { return 2; }
} }
using namespace legacy;
namespace holder { using namespace sys; }
int main() { return apply(legacy::sys::Arg{}) - 2; }
";
    one(
        "same ADL namespaces with and without the nomination",
        main,
        &[1],
        &[("namespace holder", &["acme"])],
        &[
            ("sys; }", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            ("Arg{}", ["QualifierUnstable", ANY, "Ok(acme::sys)", ANY]),
        ],
    );
    let edited = main
        .replace("namespace legacy { namespace sys {\n", "namespace acme { namespace sys {\n")
        .replace("legacy::sys::Arg", "acme::sys::Arg")
        .replace("namespace holder", "using namespace ::acme;\nnamespace holder")
        .replace("using namespace sys;", "using namespace ::legacy::sys;");
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, None);
        clang(
            &sources,
            compat,
            &edited.replace("int main", "using namespace ::acme::sys;\nint main"),
            None,
        );
    }
}

/// No respelling certifies when a component of the retained path is a macro
/// at the directive: the directive dangles and a lookup through it refuses.
#[test]
fn directive_without_a_certifiable_respelling_dangles() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
#define legacy hidden
using namespace sys;
#undef legacy
static_assert(keep() + mv() == 5);
";
    let refused = ["QualifierUnstable"; 4];
    one(
        "macro",
        main,
        &[1],
        &[("#define legacy", &["acme"])],
        &[("sys;", refused), ("keep() + mv", ["NoEvidence", ANY, "Ok(legacy::sys)", ANY])],
    );
}

/// The unrooted respelling refuses where it binds another namespace.
#[test]
fn unrooted_respelling_that_binds_elsewhere_refuses() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
namespace outer { namespace legacy { namespace sys { constexpr int keep() { return 7; } } }
using namespace ::legacy;
using namespace sys;
constexpr int g() { return mv(); } }
";
    one(
        "outer",
        main,
        &[1],
        &[("using namespace sys", &["acme"])],
        &[("sys;", ["QualifierUnstable", "QualifierUnstable", "Ok(legacy)", "Ok(legacy::sys)"])],
    );
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace("using namespace sys;", "using namespace {path};")
        .replace("return mv()", "return keep()");
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        for (path, result) in [("legacy::sys", 7), ("::legacy::sys", 3)] {
            let edited = edited.replace("{path}", path);
            clang(
                &sources,
                compat,
                &format!("{edited}\nint main() {{ return outer::g() - {result}; }}\n"),
                None,
            );
        }
    }
}

#[test]
fn macro_written_directive_is_never_listed_for_respelling() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
#define NOMINATE using namespace sys;
NOMINATE
static_assert(keep() + mv() == 5);
";
    let case = Case {
        label: "macro-written directive",
        files: &[("main.cpp", main)],
        moved: &[("main.cpp", "legacy", 1)],
        added: &[("#define NOMINATE", &["acme"])],
        rows: &[
            ("keep() +", ["NoEvidence", ANY, "Ok(legacy::sys)", ANY]),
            ("mv() ==", ["NoEvidence", ANY, "Ok(acme::sys)", ANY]),
        ],
    };
    with_session(&case, |fe, session, ctx| {
        assert!(session.respelled_directives().is_empty(), "{ctx}");
        check_rows(fe, session, main, case.rows, ctx);
    });
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace("#define NOMINATE", "using namespace ::acme;\n#define NOMINATE");
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, Some("ambiguous"));
    }
}

#[test]
fn split_nominee_at_block_scope() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
int main() { using namespace sys; return keep() + mv() - 5; }
";
    one(
        "block-scope directive",
        main,
        &[1],
        &[("int main", &["acme"])],
        &[
            ("sys; return", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            ("keep() +", ["NoEvidence", ANY, "Ok(legacy::sys)", ANY]),
            ("mv() -", ["NoEvidence", ANY, "Ok(acme::sys)", ANY]),
        ],
    );
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace("int main", "using namespace ::acme;\nint main");
    let certified = edited
        .replace("using namespace sys;", "using namespace ::legacy::sys;")
        .replace("return keep() + mv()", "return ::legacy::sys::keep() + ::acme::sys::mv()");
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, Some("ambiguous"));
        clang(&sources, compat, &certified, None);
    }
}

#[test]
fn unnamed_namespace_under_moved_nominee() {
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { namespace { constexpr int mv() { return 2; } } } }
using namespace legacy;
using namespace sys;
int main() { return keep() + mv() - 5; }
";
    one(
        "moved unnamed namespace",
        main,
        &[1],
        &[("using namespace sys", &["acme"]), ("int main", &["acme", "sys"])],
        &[
            ("sys;\nint", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            ("keep() +", ["Ok()", ANY, ANY, ANY]),
            ("mv() -", ["Ok()", ANY, ANY, ANY]),
        ],
    );
    let edited = main
        .replace(
            "namespace legacy { namespace sys { namespace {",
            "namespace acme { namespace sys { namespace {",
        )
        .replace(
            "using namespace sys;",
            "using namespace ::acme;\nusing namespace ::legacy::sys;\nusing namespace ::acme::sys;",
        );
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, None);
    }
}

#[test]
fn directive_in_an_included_header() {
    let header = "using namespace sys;\n";
    let main = "namespace legacy { namespace sys { constexpr int keep() { return 3; } } }
namespace legacy { namespace sys { constexpr int mv() { return 2; } } }
using namespace legacy;
constexpr int before_include = 0;
#include \"nominate.h\"
int main() { return keep() + mv() + before_include - 5; }
";
    let case = Case {
        label: "header directive",
        files: &[("main.cpp", main), ("nominate.h", header)],
        moved: &[("main.cpp", "legacy", 1)],
        added: &[("constexpr int before_include", &["acme"]), ("int main", &["acme", "sys"])],
        rows: &[("keep() +", ["Ok()", ANY, ANY, ANY]), ("mv() +", ["Ok()", ANY, ANY, ANY])],
    };
    with_session(&case, |fe, session, ctx| {
        let listed = session.respelled_directives();
        let [directive] = listed[..] else { panic!("{ctx}: {listed:?}") };
        let row = fe.ast.written_refs.get(directive);
        let (file, offset) = fe.sm.offset_of(row.range.lo).unwrap();
        assert!(fe.sm.file_name(file).ends_with("nominate.h"), "{ctx}");
        assert_eq!(offset as usize, header.find("sys").unwrap());
        assert_eq!(
            show(fe, respell_admissible_projected(session, directive, 0, true)),
            "Ok(legacy)",
            "{ctx}",
        );
        assert_eq!(
            respell_admissible(session, directive, 0, NsRef::Real(fe.ast.tu), false),
            Err(RequalReason::QualifierUnstable),
            "{ctx}",
        );
        check_rows(fe, session, main, case.rows, ctx);
    });
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int mv",
            "namespace acme { namespace sys { constexpr int mv",
        )
        .replace(
            "constexpr int before_include",
            "using namespace ::acme;\nconstexpr int before_include",
        )
        .replace("int main", "using namespace ::acme::sys;\nint main");
    for compat in ["19", "22"] {
        let sources = files(&[("nominate.h", header)]);
        clang(&sources, compat, &edited, Some("ambiguous"));
        let sources = files(&[("nominate.h", "using namespace ::legacy::sys;\n")]);
        clang(&sources, compat, &edited, None);
    }
}

#[test]
fn two_divided_nominees_depend_on_the_first_directive() {
    let main = "namespace legacy { namespace sys { namespace inner { constexpr int keep() { return 3; } } } }
namespace legacy { namespace sys { namespace inner { constexpr int mv() { return 2; } } } }
using namespace legacy;
using namespace sys;
using namespace inner;
int main() { return keep() + mv() - 5; }
";
    let case = Case {
        label: "two divided nominees",
        files: &[("main.cpp", main)],
        moved: &[("main.cpp", "legacy", 1)],
        added: &[
            ("using namespace sys", &["acme"]),
            ("using namespace inner", &["acme", "sys"]),
            ("int main", &["acme", "sys", "inner"]),
        ],
        rows: &[
            ("sys;\nusing", ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::sys)"]),
            (
                "inner;\nint",
                [
                    "QualifierUnstable",
                    "Ok(legacy::sys)",
                    "Ok(legacy::sys)",
                    "Ok(legacy::sys::inner)",
                ],
            ),
            ("keep() +", ["Ok()", ANY, ANY, ANY]),
            ("mv() -", ["Ok()", ANY, ANY, ANY]),
        ],
    };
    with_session(&case, |fe, session, ctx| {
        assert_eq!(
            session.respelled_directives(),
            [row(fe, main, "sys;\nusing"), row(fe, main, "inner;\nint")],
            "{ctx}",
        );
        check_rows(fe, session, main, case.rows, ctx);
    });
    let dangling = main.replace(
        "using namespace sys;",
        "#define legacy hidden\nusing namespace sys;\n#undef legacy",
    );
    let case = Case {
        label: "first directive dangles",
        files: &[("main.cpp", &dangling)],
        added: &[("#define legacy", &["acme"]), ("using namespace inner", &["acme", "sys"])],
        rows: &[("keep() +", ["NoEvidence", ANY, "Ok(legacy::sys::inner)", ANY])],
        ..case
    };
    with_session(&case, |fe, session, ctx| {
        assert!(session.respelled_directives().is_empty(), "{ctx}");
        check_rows(fe, session, &dangling, case.rows, ctx);
    });
    let edited = main
        .replace("namespace legacy { namespace sys { namespace inner { constexpr int mv",
                 "namespace acme { namespace sys { namespace inner { constexpr int mv")
        .replace("using namespace sys;", "using namespace ::acme;\nusing namespace ::legacy::sys;")
        .replace(
            "using namespace inner;",
            "using namespace ::acme::sys;\nusing namespace ::legacy::sys::inner;\nusing namespace ::acme::sys::inner;",
        );
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, None);
        clang(
            &sources,
            compat,
            &edited.replace("using namespace ::legacy::sys::inner;", "using namespace inner;"),
            Some("ambiguous"),
        );
    }
}

#[test]
fn literal_suffixes_preserve_as_written_lookup_through_respelled_nominee() {
    let main = "namespace legacy { namespace sys { constexpr int operator\"\"_keep(unsigned long long) { return 3; } } }
namespace legacy { namespace sys { constexpr int operator\"\"_mv(unsigned long long) { return 2; } } }
using namespace legacy;
using namespace sys;
int main() { return 1_keep + 1_mv - 5; }
";
    let case = Case {
        label: "literal suffixes",
        files: &[("main.cpp", main)],
        moved: &[("main.cpp", "legacy", 1)],
        added: &[("using namespace sys", &["acme"]), ("int main", &["acme", "sys"])],
        rows: &[],
    };
    with_session(&case, |fe, session, ctx| {
        let refs = fe.ast.written_refs.iter().filter(|(_, row)| row.role == RefRole::UdSuffix);
        let mut count = 0;
        for (id, _) in refs {
            count += 1;
            assert_eq!(
                respell_admissible(session, id, 0, NsRef::Real(fe.ast.tu), false),
                Ok(vec![]),
                "{ctx}",
            );
            assert_eq!(respell_admissible_projected(session, id, 0, false), Ok(vec![]), "{ctx}");
            assert_eq!(
                respell_admissible_projected(session, id, 0, true),
                Err(RequalReason::NoNameToken),
                "{ctx}",
            );
        }
        assert_eq!(count, 2, "{ctx}");
    });
    let edited = main
        .replace(
            "namespace legacy { namespace sys { constexpr int operator\"\"_mv",
            "namespace acme { namespace sys { constexpr int operator\"\"_mv",
        )
        .replace(
            "using namespace sys;",
            "using namespace ::acme;\nusing namespace ::legacy::sys;\nusing namespace ::acme::sys;",
        );
    let sources = Sources::new("", "");
    for compat in ["19", "22"] {
        clang(&sources, compat, &edited, None);
        clang(
            &sources,
            compat,
            &edited.replace("using namespace ::acme::sys;", ""),
            Some("literal operator"),
        );
    }
}

/// Wrap segments, and a divided nominee two directives deep. Before WP-5160
/// the written `using namespace msgpack;` was unreadable once `::acme` was
/// nominated before it, and every unqualified lookup after it refused
/// `NoEvidence`. Each row now has a definite answer.
#[test]
fn segment_session_answers_each_row() {
    use SplitSide::{Moved, Retained};
    let e = "namespace legacy { enum class endianness { big, little }; namespace support { namespace endian { template <typename V, endianness E> V read(const void *p){ return *(const V*)p; } inline int other(){ return 0; } }}}\n";
    let r = "#include \"e.h\"\nnamespace legacy { namespace msgpack { constexpr endianness Endianness = endianness::big; struct Reader { const char *Current; int read(); }; }}\n";
    let main = "#include \"r.h\"
using namespace legacy;
using namespace legacy::support;
using namespace msgpack;
int Reader::read(){ return endian::other() + (int)endian::read<char, Endianness>(Current); }
";
    let sources = files(&[("e.h", e), ("r.h", r), ("main.cpp", main)]);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let sym = |name: &str| ast.symbols().intern(name);
            // The location of `needle` in the header that holds `opening`.
            let cut = |opening: DeclId, text: &str, needle: &str| {
                let kw = ast.namespace_def(opening).unwrap().namespace_kw;
                let (_, offset) = fe.sm.offset_of(kw).unwrap();
                let start = Loc::from_raw(kw.to_raw() - offset);
                start.with_offset(u32::try_from(text.find(needle).unwrap()).unwrap())
            };
            let [e_legacy, e_support, e_endian] =
                ["legacy", "support", "endian"].map(|name| opening(fe, "e.h", name));
            let [r_legacy, r_msgpack] = ["legacy", "msgpack"].map(|name| opening(fe, "r.h", name));
            let seg = |opening, start, end, side| OpeningWrapSegment { opening, start, end, side };
            let support = cut(e_legacy, e, "namespace support");
            let other = cut(e_legacy, e, "inline int other");
            let reader = cut(r_legacy, r, "struct Reader");
            let segments = [
                seg(e_legacy, None, Some(support), Moved),
                seg(e_legacy, Some(support), Some(other), Retained),
                seg(e_legacy, Some(other), None, Moved),
                seg(e_support, None, Some(other), Retained),
                seg(e_support, Some(other), None, Moved),
                seg(e_endian, None, Some(other), Retained),
                seg(e_endian, Some(other), None, Moved),
                seg(r_legacy, None, Some(reader), Moved),
                seg(r_legacy, Some(reader), None, Retained),
                seg(r_msgpack, None, Some(reader), Moved),
                seg(r_msgpack, Some(reader), None, Retained),
            ];
            let paths = [
                vec![sym("acme")],
                vec![sym("acme"), sym("support")],
                vec![sym("acme"), sym("msgpack")],
            ];
            let add = |needle: &str, path: usize| AddedUsingDirective {
                at: at(fe, main, needle),
                written: &paths[path],
                rooted: true,
                target: &paths[path],
                guard: false,
                at_boundary: None,
            };
            let added = [
                add("using namespace legacy::support", 0),
                add("using namespace msgpack", 1),
                add("int Reader::read", 2),
            ];
            let session = RequalSession::with_split_segments(
                ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[e_legacy, r_legacy],
                &segments,
                sym("acme"),
                &added,
            )
            .unwrap();
            let rows = [
                ("support;", ["Ok()", "Ok(legacy)", "Ok(legacy)", ANY]),
                (
                    "msgpack;",
                    ["QualifierUnstable", "Ok(legacy)", "Ok(legacy)", "Ok(legacy::msgpack)"],
                ),
                ("Reader::read", ["Ok()", "Ok(legacy::msgpack)", "Ok(legacy::msgpack)", ANY]),
                // `endian` is divided and both parts are nominated.
                ("endian::other", ["QualifierUnstable", ANY, ANY, ANY]),
                ("other() +", ["QualifierUnstable", "Ok(acme::support::endian)", ANY, ANY]),
                ("endian::read", ["QualifierUnstable", ANY, ANY, ANY]),
                ("read<char", ["QualifierUnstable", "Ok(legacy::support::endian)", ANY, ANY]),
                ("Endianness>", ["Ok()", ANY, "Ok(acme::msgpack)", ANY]),
            ];
            assert_eq!(session.respelled_directives(), [row(fe, main, "msgpack;")]);
            check_rows(fe, &session, main, &rows, &format!("c{compat}"));
        });
    }
}

#[test]
fn segmented_directives_edit_builds_and_runs() {
    let edited_e = "namespace acme { enum class endianness { big, little }; }
namespace legacy::support::endian {
  template<class V, acme::endianness E> V read(const void *p) { return *(const V*)p; }
}
namespace acme::support::endian { inline int other() { return 0; } }
";
    let edited_r = "#include \"e.h\"
namespace acme::msgpack { constexpr endianness Endianness = endianness::big; }
namespace legacy::msgpack { struct Reader { const char *Current; int read(); }; }
";
    let edited_main = "#include \"r.h\"
using namespace legacy;
using namespace ::acme;
using namespace legacy::support;
using namespace ::acme::support;
using namespace ::legacy::msgpack;
using namespace ::acme::msgpack;
int Reader::read() {
  return acme::support::endian::other()
      + (int)legacy::support::endian::read<char, Endianness>(Current);
}
int main() { return Reader{\"*\"}.read() - 42; }
";
    let edited = files(&[("e.h", edited_e), ("r.h", edited_r)]);
    for compat in ["19", "22"] {
        clang(&edited, compat, edited_main, None);
        clang(
            &edited,
            compat,
            &edited_main.replace("using namespace ::legacy::msgpack;", "using namespace msgpack;"),
            Some("ambiguous"),
        );
    }
}
