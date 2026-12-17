//! A retained unqualified C-language-linkage definition is
//! namespace-independent (`[dcl.link]/6-7`, WP-5408): when the namespace that
//! holds its other declarations is renamed in place, the rooted-spelling
//! queries return the keep-as-written verdict
//! `RequalReason::Unchanged(UnchangedDeclarator::CLanguageLinkage(record))`
//! instead of a refusal. Other sites keep their previous results.

use kiln_driver::{UnchangedDeclarator, respell_admissible};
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
