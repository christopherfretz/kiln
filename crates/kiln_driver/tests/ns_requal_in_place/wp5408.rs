//! A retained unqualified C-language-linkage definition is
//! namespace-independent (`[dcl.link]/6-7`, WP-5408): when the namespace that
//! holds its other declarations is renamed in place, the rooted-spelling
//! queries return the keep-as-written verdict
//! `RequalReason::Unchanged(UnchangedDeclarator::CLanguageLinkage(record))`
//! instead of a refusal. Other sites keep their previous results.

use kiln_ast::linkage::LanguageLinkage;
use kiln_driver::{OpeningWrapSegment, SplitSide, UnchangedDeclarator, respell_admissible};
use kiln_source::symbol::Symbol;

use super::member::clang;
use super::*;

use RequalReason as R;

const HEADER: &str = "#pragma once\nnamespace legacy { extern \"C\" { extern int c_var; } }\n";

/// Reduced from real code: a user-defined literal in a nested namespace, a
/// using-directive naming it, and a global C-language-linkage definition.
const MAIN: &str = "#include \"dep/dep.h\"
namespace legacy { struct M { unsigned long long v; }; extern \"C\" { extern int c_var; } namespace literals { constexpr M operator\"\"_m(unsigned long long v) { return {v}; } } }
using namespace legacy::literals;
static_assert((5_m).v == 5);
inline int k() { return legacy::c_var; }
extern \"C\" { int c_var = 1; }
int main() { return k() - 1; }
";

const FN_HEADER: &str = "#pragma once\nnamespace legacy { extern \"C\" { int c_fn(); } }\n";

const FN_MAIN: &str = "#include \"dep/dep.h\"
namespace legacy { extern \"C\" { int c_fn(); } }
inline int k() { return legacy::c_fn(); }
extern \"C\" int c_fn() { return 0; }
int main() { return k(); }
";

/// The unit at `main.cpp` including `dep/dep.h` (the repro's layout).
fn unit(header: &str, main: &str) -> Sources {
    let sources = Sources::new("", main);
    write_header(&sources, header);
    sources
}

fn write_header(sources: &Sources, header: &str) {
    std::fs::create_dir_all(sources.0.join("dep")).unwrap();
    std::fs::write(sources.0.join("dep/dep.h"), header).unwrap();
}

/// The `Redecl` row of `name` inside the last `needle` of the main file.
fn redecl(fe: &FrontEnd<'_, '_>, source: &str, needle: &str, name: &str) -> WrittenRefId {
    let offset = source.rfind(needle).unwrap() + needle.find(name).unwrap();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing Redecl row for {name} in {needle}"))
}

/// Every `legacy` opening in translation-unit order (`dep/dep.h` first).
fn legacy_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    let legacy = fe.ast.symbols().intern("legacy");
    let openings: Vec<_> = fe
        .ast
        .namespace_defs()
        .filter(|n| fe.ast.decls.get(n.decl).name().as_ident() == Some(legacy))
        .map(|n| n.decl)
        .collect();
    assert_eq!(openings.first(), Some(&opening(fe, "dep.h", "legacy")));
    openings
}

fn plain<'a>(fe: &FrontEnd<'a, '_>) -> RequalSession<'a, 'static> {
    RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE)
}

fn retained<'a>(fe: &FrontEnd<'a, '_>, openings: &[DeclId]) -> RequalSession<'a, 'static> {
    let acme = fe.ast.symbols().intern("acme");
    let pp = fe.pp.record().unwrap();
    RequalSession::with_retained_openings(fe.ast, fe.sm, pp, openings, acme, &[]).unwrap()
}

/// The repro and its function variant: the retained global definition gets
/// the verdict from `respell_out_of_line_in_place` and from rooted
/// `respell_admissible` on the retained session, and every other request on
/// that row keeps its main result. The program that keeps the definition as
/// written compiles and runs; the rooted respelling drops the global binding.
fn check_keep_verdict(
    (header, main): (&str, &str),
    (needle, name, use_expr): (&str, &str, &str),
    main_opening_only_keeps: bool,
) {
    let sources = unit(header, main);
    for compat in ["19", "22"] {
        write_header(&sources, header);
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let tu = NsRef::Real(ast.tu);
            let openings = legacy_openings(fe);
            assert_eq!(openings.len(), 2);
            let id = redecl(fe, main, needle, name);
            let record = ast.language_linkage_record(ast.written_refs.declared(id).unwrap());
            assert!(record.all_redecls_c_linkage, "c{compat} {name}");
            let cert = UnchangedDeclarator::CLanguageLinkage(record);
            assert_eq!(cert.label(), "unchanged: C language linkage");
            let verdict = Err(R::Unchanged(cert));
            let tag = format!("c{compat} {name}");

            // In-place query (plain session): every opening, the header
            // opening alone (the main-file opening is then retained), and the
            // main-file opening alone.
            let session = plain(fe);
            assert_eq!(respell_out_of_line_in_place(&session, id, &openings, acme), verdict);
            let header_only = respell_out_of_line_in_place(&session, id, &openings[..1], acme);
            assert_eq!(header_only, verdict, "{tag}");
            let main_only = respell_out_of_line_in_place(&session, id, &openings[1..], acme);
            if main_opening_only_keeps {
                assert_eq!(main_only, verdict, "{tag}");
            } else {
                // The retained header opening keeps `legacy`, so the retained
                // use `legacy::literals` would not follow the move: main's
                // refusal stays.
                assert_eq!(main_only, Err(R::DeclaratorId), "{tag}");
            }

            // Retained-session query: rooted requests at the new root and at
            // the global namespace get the verdict.
            let split = retained(fe, &openings);
            for target in [NsRef::New(0), tu] {
                let rooted = respell_admissible(&split, id, 0, target, true);
                assert_eq!(rooted, verdict, "{tag} {target:?}");
            }
            // Main results: the keep-as-written test, an unrooted request, a
            // nonzero `replaced`, and the in-place query on a split session.
            assert_eq!(respell_admissible(&split, id, 0, tu, false), Ok(vec![]), "{tag}");
            let unrooted = respell_admissible(&split, id, 0, NsRef::New(0), false);
            assert_eq!(unrooted, Err(R::NoEvidence), "{tag}");
            for target in [NsRef::New(0), tu] {
                let replaced = respell_admissible(&split, id, 1, target, true);
                assert_eq!(replaced, Err(R::UnsupportedForm), "{tag} {target:?}");
            }
            let in_split = respell_out_of_line_in_place(&split, id, &openings, acme);
            assert_eq!(in_split, Err(R::UnsupportedForm), "{tag}");
        });

        write_header(&sources, &header.replace("legacy", "acme"));
        let kept = main.replace("legacy", "acme").replacen(
            "int main()",
            &format!("int global_use() {{ return {use_expr}; }}\nint main()"),
            1,
        );
        clang(&sources, compat, &kept, None);
        let rooted = needle.replacen(name, &format!("::acme::{name}"), 1);
        assert!(kept.contains(needle));
        let rooted = kept.replacen(needle, &rooted, 1);
        clang(&sources, compat, &rooted, Some("in the global namespace"));
    }
}

#[test]
fn retained_c_linkage_variable_definition_is_kept_as_written() {
    check_keep_verdict((HEADER, MAIN), ("int c_var = 1;", "c_var", "::c_var - 1"), false);
}

#[test]
fn retained_c_linkage_function_definition_is_kept_as_written() {
    check_keep_verdict(
        (FN_HEADER, FN_MAIN),
        ("int c_fn() { return 0; }", "c_fn", "::c_fn()"),
        true,
    );
}

/// One control row, queried with `replaced` on the retained session.
struct Control {
    label: &'static str,
    main: &'static str,
    needle: &'static str,
    name: &'static str,
    replaced: u8,
}

/// Main's results, given `acme` and `route`: `respell_out_of_line_in_place`
/// with every opening and with the last opening alone, then on the retained
/// session `respell_admissible` rooted at `NsRef::New(0)`, rooted at the
/// global namespace, and unrooted at `NsRef::New(0)`.
type Expected = fn(Symbol, Symbol) -> [Result<Vec<Symbol>, RequalReason>; 5];

fn check_control(control: &Control, expected: Expected) {
    let sources = unit(HEADER, control.main);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let route = ast.symbols().intern("route");
            let openings = legacy_openings(fe);
            let last = &openings[openings.len() - 1..];
            let id = redecl(fe, control.main, control.needle, control.name);
            let session = plain(fe);
            let split = retained(fe, &openings);
            let r = control.replaced;
            let actual = [
                respell_out_of_line_in_place(&session, id, &openings, acme),
                respell_out_of_line_in_place(&session, id, last, acme),
                respell_admissible(&split, id, r, NsRef::New(0), true),
                respell_admissible(&split, id, r, NsRef::Real(ast.tu), true),
                respell_admissible(&split, id, r, NsRef::New(0), false),
            ];
            assert_eq!(actual, expected(acme, route), "c{compat} {}", control.label);
        });
    }
}

/// Controls pinned to their results on main: C++-linkage out-of-line variable
/// and function definitions still certify or refuse as before.
#[test]
fn cxx_linkage_controls_keep_their_main_results() {
    let controls: [(Control, Expected); 2] = [
        (
            Control {
                label: "C++-linkage variable",
                main: "#include \"dep/dep.h\"\nnamespace legacy { extern int x; }\nint legacy::x = 1;\n",
                needle: "legacy::x = 1",
                name: "x",
                replaced: 1,
            },
            |acme, _| {
                [
                    Ok(vec![acme]),
                    Ok(vec![acme]),
                    Ok(vec![acme]),
                    Err(R::QualifierUnstable),
                    Ok(vec![acme]),
                ]
            },
        ),
        (
            Control {
                label: "C++-linkage function",
                main: "#include \"dep/dep.h\"\nnamespace legacy { int f(); }\nint legacy::f() { return 0; }\n",
                needle: "legacy::f()",
                name: "f",
                replaced: 1,
            },
            |acme, _| {
                [
                    Ok(vec![acme]),
                    Ok(vec![acme]),
                    Ok(vec![acme]),
                    Err(R::QualifierUnstable),
                    Ok(vec![acme]),
                ]
            },
        ),
    ];
    for (control, expected) in &controls {
        check_control(control, *expected);
    }
}

/// Controls pinned to their results on main: C-language-linkage definitions
/// inside the moved namespace (unqualified, and qualified with and without
/// their own linkage block) are not given the verdict, nor is a non-defining
/// global C-language-linkage redeclaration.
#[test]
fn c_linkage_controls_keep_their_main_results() {
    let controls: [(Control, Expected); 4] = [
        (
            Control {
                label: "unqualified C definition inside the moved namespace",
                main: "#include \"dep/dep.h\"\nnamespace legacy { extern \"C\" { int c_var = 1; } }\n",
                needle: "int c_var = 1;",
                name: "c_var",
                replaced: 0,
            },
            |_, _| {
                [
                    Err(R::DeclaratorId),
                    Err(R::DeclaratorId),
                    Err(R::GccPortability),
                    Err(R::QualifierUnstable),
                    Err(R::GccPortability),
                ]
            },
        ),
        (
            Control {
                label: "qualified C definition inside the moved namespace",
                main: "#include \"dep/dep.h\"\nnamespace legacy { namespace route { extern \"C\" { int c_q(); } } int route::c_q() { return 0; } }\n",
                needle: "route::c_q() {",
                name: "c_q",
                replaced: 0,
            },
            |acme, route| {
                [
                    Ok(vec![acme, route]),
                    Ok(vec![acme, route]),
                    Ok(vec![acme]),
                    Err(R::QualifierUnstable),
                    Ok(vec![acme]),
                ]
            },
        ),
        (
            Control {
                label: "qualified C definition in its own linkage block inside the moved namespace",
                main: "#include \"dep/dep.h\"\nnamespace legacy { namespace route { extern \"C\" { int c_q(); } } extern \"C\" { int route::c_q() { return 0; } } }\n",
                needle: "route::c_q() {",
                name: "c_q",
                replaced: 0,
            },
            |acme, _| {
                [
                    Err(R::NoEvidence),
                    Err(R::NoEvidence),
                    Ok(vec![acme]),
                    Err(R::QualifierUnstable),
                    Ok(vec![acme]),
                ]
            },
        ),
        (
            Control {
                label: "non-defining global C redeclaration",
                main: "#include \"dep/dep.h\"\nextern \"C\" { extern int c_var; }\nextern \"C\" { int c_var = 1; }\n",
                needle: "extern int c_var; }",
                name: "c_var",
                replaced: 0,
            },
            |_, _| {
                let none = Err(R::NoEvidence);
                [Err(R::DeclaratorId), Err(R::DeclaratorId), none.clone(), none.clone(), none]
            },
        ),
    ];
    for (control, expected) in &controls {
        check_control(control, *expected);
    }
}

/// One expected result in a [`Boundary`] row.
enum Want {
    /// The keep-as-written verdict for the row's own linkage record.
    Keep,
    /// `Ok(vec![])`: the spelling as written is certified.
    Written,
    /// A refusal, as on main.
    Refused(RequalReason),
}

/// One scope-boundary row. `selected` indexes the `legacy` openings in
/// translation-unit order (`dep/dep.h` first). `want` lists, in order:
/// `respell_out_of_line_in_place` on the plain session with the selected
/// openings, then on `RequalSession::with_retained_openings` over the same
/// openings `respell_admissible` with `replaced == 0` rooted at
/// `NsRef::New(0)`, rooted at the global namespace, unrooted at
/// `NsRef::New(0)`, and unrooted at the global namespace.
struct Boundary {
    label: &'static str,
    header: &'static str,
    main: &'static str,
    needle: &'static str,
    name: &'static str,
    selected: &'static [usize],
    want: [Want; 5],
}

/// Checks `row` at compat 19 and 22 on both query paths. A row expecting the
/// verdict must carry C language linkage on every redeclaration
/// (`[dcl.link]`).
fn check_boundary(row: &Boundary) {
    let sources = unit(row.header, row.main);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let tu = NsRef::Real(ast.tu);
            let openings = legacy_openings(fe);
            let selected: Vec<_> = row.selected.iter().map(|&i| openings[i]).collect();
            let id = redecl(fe, row.main, row.needle, row.name);
            let record = ast.language_linkage_record(ast.written_refs.declared(id).unwrap());
            let tag = format!("c{compat} {}", row.label);
            if row.want.iter().any(|w| matches!(w, Want::Keep)) {
                assert!(record.all_redecls_c_linkage, "{tag}");
            }
            let verdict = Err(R::Unchanged(UnchangedDeclarator::CLanguageLinkage(record)));
            let plain = respell_out_of_line_in_place(&plain(fe), id, &selected, acme);
            let split = retained(fe, &selected);
            let actual = [
                plain,
                respell_admissible(&split, id, 0, NsRef::New(0), true),
                respell_admissible(&split, id, 0, tu, true),
                respell_admissible(&split, id, 0, NsRef::New(0), false),
                respell_admissible(&split, id, 0, tu, false),
            ];
            let expected = row.want.each_ref().map(|want| match want {
                Want::Keep => verdict.clone(),
                Want::Written => Ok(vec![]),
                Want::Refused(reason) => Err(reason.clone()),
            });
            assert_eq!(actual, expected, "{tag}");
        });
    }
}

const RETAINED_OPENING_MAIN: &str = "#include \"dep/dep.h\"
namespace legacy { extern \"C\" { extern int c_var; } }
namespace legacy { extern \"C\" { int c_var = 1; } }
";

/// F1(a): an unqualified C definition inside a RETAINED (unselected) opening
/// of the renamed namespace itself, or of a namespace nested in it, is outside
/// the moved namespace: that opening keeps the name `legacy`, and
/// `[dcl.link]/6-7` make the definition the same variable as the moved
/// `acme::c_var`. On main every rooted query refused (`DeclaratorId` on the
/// plain path, `QualifierUnstable` on the retained session). Selecting the
/// definition's own opening moves it, and the main results stay.
#[test]
fn c_linkage_definition_in_retained_legacy_opening_is_kept_as_written() {
    use R::{DeclaratorId, GccPortability, QualifierUnstable};
    use Want::{Keep, Refused, Written};
    let nested =
        "#include \"dep/dep.h\"\nnamespace legacy::inner { extern \"C\" { int c_var = 1; } }\n";
    let rows = [
        Boundary {
            label: "retained opening, header opening selected",
            header: HEADER,
            main: RETAINED_OPENING_MAIN,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0],
            want: [Keep, Keep, Keep, Refused(QualifierUnstable), Written],
        },
        Boundary {
            label: "retained opening, main-file declaring opening selected",
            header: HEADER,
            main: RETAINED_OPENING_MAIN,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[1],
            want: [Keep, Keep, Keep, Refused(QualifierUnstable), Written],
        },
        Boundary {
            label: "retained opening, both declaring openings selected",
            header: HEADER,
            main: RETAINED_OPENING_MAIN,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0, 1],
            want: [Keep, Keep, Keep, Refused(QualifierUnstable), Written],
        },
        Boundary {
            label: "defining opening selected (moved): main results",
            header: HEADER,
            main: RETAINED_OPENING_MAIN,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0, 1, 2],
            want: [
                Refused(DeclaratorId),
                Refused(GccPortability),
                Refused(QualifierUnstable),
                Refused(GccPortability),
                Written,
            ],
        },
        Boundary {
            label: "retained legacy::inner opening, header opening selected",
            header: HEADER,
            main: nested,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0],
            want: [Keep, Keep, Keep, Refused(QualifierUnstable), Written],
        },
        Boundary {
            label: "legacy::inner opening selected (moved): main results",
            header: HEADER,
            main: nested,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0, 1],
            want: [
                Refused(DeclaratorId),
                Refused(QualifierUnstable),
                Refused(QualifierUnstable),
                Refused(QualifierUnstable),
                Written,
            ],
        },
    ];
    for row in &rows {
        check_boundary(row);
    }
}

/// F1(b): the same `[dcl.link]/6-7` pattern for a definition in another named
/// namespace, in an inline namespace, and as a braceless
/// `extern "C" int c_var = 1;` at global scope. Each binds `c_var` in its own
/// namespace scope and lies outside the moved namespace. Main refused every
/// rooted query (`DeclaratorId` on the plain path, `NoEvidence` on the
/// retained session).
#[test]
fn c_linkage_definition_in_other_namespaces_is_kept_as_written() {
    use Want::{Keep, Refused, Written};
    let mains = [
        (
            "named namespace",
            "#include \"dep/dep.h\"\nnamespace other { extern \"C\" { int c_var = 1; } }\n",
        ),
        (
            "inline namespace",
            "#include \"dep/dep.h\"\ninline namespace v1 { extern \"C\" { int c_var = 1; } }\n",
        ),
        ("braceless global", "#include \"dep/dep.h\"\nextern \"C\" int c_var = 1;\n"),
    ];
    for (label, main) in mains {
        check_boundary(&Boundary {
            label,
            header: HEADER,
            main,
            needle: "int c_var = 1;",
            name: "c_var",
            selected: &[0],
            want: [Keep, Keep, Keep, Refused(R::NoEvidence), Written],
        });
    }
}

/// F1(c): `RequalSession::with_split_segments` gives the `[dcl.link]/6-7`
/// verdict too: for a definition in the `Retained` tail segment of a split
/// main-file `legacy` opening, and for a global definition with every opening
/// wholly `Moved`. Main refused the rooted queries (`QualifierUnstable` for
/// the cut, `NoEvidence` for the global definition). The plain in-place query
/// gives the verdict only for the global definition: the cut opening is
/// selected there, so the definition lies inside the moved namespace.
#[test]
fn c_linkage_definition_outside_moved_segments_is_kept_as_written() {
    let cut_main = "#include \"dep/dep.h\"
namespace legacy { extern \"C\" { extern int c_var; }
extern \"C\" { int c_var = 1; } }
";
    let global_main = "#include \"dep/dep.h\"
namespace legacy { extern \"C\" { extern int c_var; } }
extern \"C\" { int c_var = 1; }
";
    let cases = [
        (
            "retained tail segment",
            cut_main,
            Some("extern \"C\" { int c_var"),
            Err(R::DeclaratorId),
            R::QualifierUnstable,
        ),
        ("global definition", global_main, None, Ok(()), R::NoEvidence),
    ];
    for (label, main, cut_at, plain_keeps, unrooted_new) in cases {
        let sources = unit(HEADER, main);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let tu = NsRef::Real(ast.tu);
                let openings = legacy_openings(fe);
                assert_eq!(openings.len(), 2);
                let id = redecl(fe, main, "int c_var = 1;", "c_var");
                let record = ast.language_linkage_record(ast.written_refs.declared(id).unwrap());
                assert!(record.all_redecls_c_linkage);
                let verdict = Err(R::Unchanged(UnchangedDeclarator::CLanguageLinkage(record)));
                let tag = format!("c{compat} {label}");
                let whole = |opening| OpeningWrapSegment {
                    opening,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                };
                let mut segments = vec![whole(openings[0])];
                if let Some(needle) = cut_at {
                    let offset = u32::try_from(main.find(needle).unwrap()).unwrap();
                    let cut = fe.sm.loc(fe.main_file.unwrap(), offset);
                    let side = |start, end, side| OpeningWrapSegment {
                        opening: openings[1],
                        start,
                        end,
                        side,
                    };
                    segments.push(side(None, Some(cut), SplitSide::Moved));
                    segments.push(side(Some(cut), None, SplitSide::Retained));
                } else {
                    segments.push(whole(openings[1]));
                }
                let pp = fe.pp.record().unwrap();
                let split = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    pp,
                    &openings,
                    &segments,
                    acme,
                    &[],
                )
                .unwrap();
                for target in [NsRef::New(0), tu] {
                    let rooted = respell_admissible(&split, id, 0, target, true);
                    assert_eq!(rooted, verdict, "{tag} {target:?}");
                }
                let unrooted = respell_admissible(&split, id, 0, NsRef::New(0), false);
                assert_eq!(unrooted, Err(unrooted_new.clone()), "{tag}");
                assert_eq!(respell_admissible(&split, id, 0, tu, false), Ok(vec![]), "{tag}");
                let in_place = respell_out_of_line_in_place(&plain(fe), id, &openings, acme);
                let expected = plain_keeps.map_or_else(Err, |()| verdict.clone());
                assert_eq!(in_place, expected, "{tag}");
            });
        }
    }
}

/// F1(d): sites without the verdict keep today's results, which are main's.
/// - Internal linkage (`[basic.link]`): a `static` name declared in
///   `extern "C"` has no C language linkage (`[dcl.link]/5` gives a language
///   linkage only to names with external linkage). `extern "C" { static int
///   s_var = 1; }` alone has no `Redecl` row to query, so its `extern`
///   redeclaration is queried, and a `static` function chain is queried at
///   its definition, with and without a `static` declaration in `legacy`.
/// - The mixed chain `extern "C" int c_fn(); int c_fn() { ... }`: the
///   definition inherits C language linkage but carries no linkage
///   specification, so not every redeclaration carries it individually.
/// - A block-scope `extern int c_var;` inside an `extern "C"` function.
#[test]
fn c_linkage_negative_boundaries_keep_their_main_results() {
    use R::{DeclaratorId, GccPortability, NoEvidence, NotNamespaceMember, QualifierUnstable};
    use Want::{Refused, Written};
    let static_var = "#include \"dep/dep.h\"\nextern \"C\" { static int s_var = 1; }\nextern \"C\" { extern int s_var; }\n";
    let static_fn = "#include \"dep/dep.h\"\nextern \"C\" { static int s_fn(); }\nextern \"C\" { static int s_fn() { return 0; } }\n";
    let static_fn_legacy = "#include \"dep/dep.h\"\nnamespace legacy { extern \"C\" { static int s_fn(); } }\nextern \"C\" { static int s_fn(); }\nextern \"C\" { static int s_fn() { return 0; } }\n";
    let mixed = "#include \"dep/dep.h\"\nextern \"C\" int c_fn();\nint c_fn() { return 0; }\n";
    let block = "#include \"dep/dep.h\"\nextern \"C\" { inline int g() { extern int c_var; return c_var; } }\n";
    let internal = || {
        [
            Refused(DeclaratorId),
            Refused(QualifierUnstable),
            Refused(GccPortability),
            Refused(QualifierUnstable),
            Written,
        ]
    };
    let rows = [
        Boundary {
            label: "extern redeclaration of a static C-block variable",
            header: HEADER,
            main: static_var,
            needle: "extern int s_var;",
            name: "s_var",
            selected: &[0],
            want: internal(),
        },
        Boundary {
            label: "static C-block function definition",
            header: HEADER,
            main: static_fn,
            needle: "int s_fn() { return 0; }",
            name: "s_fn",
            selected: &[0],
            want: internal(),
        },
        Boundary {
            label: "static C-block function definition, static legacy declaration moved",
            header: HEADER,
            main: static_fn_legacy,
            needle: "int s_fn() { return 0; }",
            name: "s_fn",
            selected: &[0, 1],
            want: internal(),
        },
        Boundary {
            label: "mixed chain definition",
            header: FN_HEADER,
            main: mixed,
            needle: "int c_fn() { return 0; }",
            name: "c_fn",
            selected: &[0],
            want: [
                Refused(DeclaratorId),
                Refused(QualifierUnstable),
                Refused(QualifierUnstable),
                Refused(QualifierUnstable),
                Refused(QualifierUnstable),
            ],
        },
        Boundary {
            label: "block-scope extern declaration",
            header: HEADER,
            main: block,
            needle: "extern int c_var;",
            name: "c_var",
            selected: &[0],
            want: [
                Refused(NotNamespaceMember),
                Refused(DeclaratorId),
                Refused(DeclaratorId),
                Refused(DeclaratorId),
                Refused(NoEvidence),
            ],
        },
    ];
    for row in &rows {
        check_boundary(row);
    }

    // The linkage records behind those results, and the missing row for the
    // lone static definition.
    let sources = unit(HEADER, static_var);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let needle = "int s_var = 1;";
            let offset = static_var.find(needle).unwrap() + needle.find("s_var").unwrap();
            let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
            assert!(fe.ast.written_refs.iter().all(|(_, r)| r.range.lo != loc), "c{compat}");
            let id = redecl(fe, static_var, "extern int s_var;", "s_var");
            let decl = fe.ast.written_refs.declared(id).unwrap();
            let record = fe.ast.language_linkage_record(decl);
            assert_eq!(record.linkage, LanguageLinkage::None, "c{compat}");
        });
    }
    let sources = unit(FN_HEADER, mixed);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let id = redecl(fe, mixed, "int c_fn() { return 0; }", "c_fn");
            let record = fe.ast.language_linkage_record(fe.ast.written_refs.declared(id).unwrap());
            assert_eq!((record.linkage, record.lexical_spec), (LanguageLinkage::C, None));
        });
    }
}

/// F2: the split path gives the `[dcl.link]/6-7` verdict without a
/// redeclaration in a moved opening. `c_other` has no declaration in
/// `legacy` at all; it keeps its name whatever the rename does. The plain
/// path needs a redeclaration in a selected opening (main's `DeclaratorId`
/// stays), while rooted `respell_admissible` at the global namespace on the
/// retained session gives the verdict (main: `GccPortability`). Rooted at the
/// new root it keeps main's `QualifierUnstable`.
#[test]
fn split_verdict_does_not_need_a_moved_redeclaration() {
    use Want::{Keep, Refused, Written};
    check_boundary(&Boundary {
        label: "C definition unrelated to the renamed namespace",
        header: HEADER,
        main: "#include \"dep/dep.h\"\nextern \"C\" { extern int c_other; }\nextern \"C\" { int c_other = 1; }\n",
        needle: "int c_other = 1;",
        name: "c_other",
        selected: &[0],
        want: [
            Refused(R::DeclaratorId),
            Refused(R::QualifierUnstable),
            Keep,
            Refused(R::QualifierUnstable),
            Written,
        ],
    });
}
