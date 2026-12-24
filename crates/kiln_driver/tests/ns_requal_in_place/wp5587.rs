//! Unqualified enumerators found through a `using enum` shadow in a scope the
//! lookup visits, each next to its `using E::a;` twin (`[enum.udecl]`,
//! `[basic.lookup.unqual]`, WP-5587).

use std::collections::BTreeMap;

use kiln_ast::decl::DeclKind;
use kiln_ast::written_refs::{QualStep, RefRole, RouteKind, RouteState};
use kiln_driver::{
    UsingDeclarationRoutes, UsingRouteUnknown, projected_respell_target, requal_admissible,
    respell_admissible, respell_admissible_projected, respell_admissible_written,
    using_declaration_routes,
};
use kiln_source::symbol::Symbol;

use super::*;

#[path = "wp5587/forms.rs"]
mod forms;

const TARGET_ARGS: &[&str] = &["-std=c++20", "--target=x86_64-unknown-linux-gnu"];

/// How a program introduces the enumerators of the enumeration it writes as
/// `<<E>>`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Form {
    UsingEnum,
    Twin,
}

/// `program` with every `<<E>>` line replaced by the introduction of `form`.
fn written(program: &str, form: Form) -> String {
    let mut out = String::new();
    for line in program.lines() {
        match line.strip_prefix("<<").and_then(|l| l.strip_suffix(">>")) {
            Some(e) if form == Form::UsingEnum => out += &["using enum ", e, ";"].concat(),
            Some(e) => out += &["using ", e, "::a;"].concat(),
            None => out.push_str(line),
        }
        out.push('\n');
    }
    out
}

/// The 1-based lines of `program` that hold an introduction.
fn intro_lines(program: &str) -> Vec<u32> {
    (1..).zip(program.lines()).filter(|(_, l)| l.starts_with("<<")).map(|(n, _)| n).collect()
}

fn line_of(fe: &FrontEnd<'_, '_>, d: DeclId) -> u32 {
    fe.sm.line_col(fe.sm.spelling_loc(fe.ast.decls.get(d).loc())).map_or(0, |lc| lc.line)
}

fn name_of(fe: &FrontEnd<'_, '_>, d: DeclId) -> String {
    if fe.ast.first(d) == fe.ast.first(fe.ast.tu) {
        return "::".to_owned();
    }
    let mut out = String::new();
    kiln_ast::types::TypeNames::write_decl_name(fe.ast, d, true, &mut out);
    out
}

fn owner_text(fe: &FrontEnd<'_, '_>, r: Result<NsRef, RequalReason>) -> String {
    match r {
        Ok(NsRef::Real(d)) => name_of(fe, d),
        Ok(NsRef::New(n)) => format!("new{n}"),
        Err(e) => format!("{e:?}"),
    }
}

/// The `Expr` rows spelled `a` outside the introductions, by line and column.
fn uses(fe: &FrontEnd<'_, '_>, program: &str) -> BTreeMap<(u32, u32), WrittenRefId> {
    let intro = intro_lines(program);
    fe.ast
        .written_refs
        .iter()
        .filter(|(_, r)| r.role == RefRole::Expr && fe.sm.span_text(r.range) == Some("a"))
        .filter_map(|(id, r)| {
            let lc = fe.sm.line_col(fe.sm.spelling_loc(r.range.lo))?;
            (!intro.contains(&lc.line)).then_some(((lc.line, lc.col), id))
        })
        .collect()
}

/// The route state, flags and routes of `row`, with the line of each route's
/// found declaration and the kind of its introducer dropped.
fn routes_text(fe: &FrontEnd<'_, '_>, row: WrittenRefId) -> String {
    let (ast, refs) = (fe.ast, &fe.ast.written_refs);
    let mut out = format!("{:?}/{:#x}", refs.route_state(row), refs.route_flags(row));
    for route in refs.routes(row) {
        let (kind, scope) = match route.kind {
            RouteKind::Ordinary { scope, .. } => ("ord", scope),
            RouteKind::Qualified { ns, .. } => ("qual", ns),
            other => panic!("{other:?}"),
        };
        let steps: Vec<String> = refs
            .qual_steps(route)
            .iter()
            .map(|s| match *s {
                QualStep::Inline(ns) => format!("inline:{}", name_of(fe, ns)),
                QualStep::Udir(d) => {
                    format!("udir:{}", name_of(fe, ast.using_directive_scopes(d).unwrap().1))
                }
                QualStep::AnonRecord(_) => "anon".to_owned(),
            })
            .collect();
        let route = format!(
            " {kind}({} [{}] {:?} {}@{})",
            name_of(fe, scope),
            steps.join(","),
            ast.decls.get(route.found).kind(),
            name_of(fe, route.found),
            line_of(fe, route.found),
        );
        out.push_str(&route);
    }
    out
}

/// What the projected accessors answer for `row` in `sess`.
fn answers(fe: &FrontEnd<'_, '_>, sess: &RequalSession<'_, '_>, row: WrittenRefId) -> Vec<String> {
    let mut out = vec![owner_text(fe, sess.projected_ref_owner(row))];
    for replaced in [0, 1] {
        out.push(owner_text(fe, projected_respell_target(sess, row, replaced)));
        for rooted in [false, true] {
            out.push(match respell_admissible_projected(sess, row, replaced, rooted) {
                Ok(v) => {
                    v.iter().map(|&s| fe.ast.symbols().as_str(s)).collect::<Vec<_>>().join("::")
                }
                Err(e) => format!("{e:?}"),
            });
        }
    }
    out
}

/// Every opening of a named namespace in source order.
fn named_openings(fe: &FrontEnd<'_, '_>) -> Vec<DeclId> {
    fe.ast
        .namespace_defs()
        .map(|d| d.decl)
        .filter(|&d| fe.ast.decls.get(d).name().as_ident().is_some())
        .collect()
}

/// The routes of each use, then its answers in the unedited session, with
/// each named namespace renamed, with each opening split off by itself (the
/// partial moves), and with each `using`-declaration removed.
fn facts(program: &str, form: Form, compat: &str) -> BTreeMap<(u32, u32), Vec<String>> {
    let src = written(program, form);
    let mut out = BTreeMap::new();
    Sources::new("", &src).check_with_args(compat, TARGET_ARGS, |fe| {
        let ast = fe.ast;
        let pp = fe.pp.record().unwrap();
        let acme = ast.symbols().intern("acme");
        let acme_path = [acme];
        for (at, row) in uses(fe, program) {
            let mut lines = vec![routes_text(fe, row)];
            let none = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            lines.push(format!("none: {:?}", answers(fe, &none, row)));
            let mut renamed: Vec<DeclId> = Vec::new();
            for (i, open) in named_openings(fe).into_iter().enumerate() {
                let ns = ast.primary_context(open);
                if !renamed.contains(&ns) {
                    renamed.push(ns);
                    let rename_ns = [(ns, &acme_path[..])];
                    let cf = NsCounterfactual { rename_ns: &rename_ns, ..NsCounterfactual::NONE };
                    let sess = RequalSession::new(ast, fe.sm, pp, &cf);
                    lines.push(format!(
                        "rename {}: {:?}",
                        name_of(fe, ns),
                        answers(fe, &sess, row)
                    ));
                }
                let split =
                    RequalSession::with_retained_openings(ast, fe.sm, pp, &[open], acme, &[]);
                lines.push(match split {
                    Ok(sess) => format!("split {i}: {:?}", answers(fe, &sess, row)),
                    Err(e) => format!("split {i}: no session {e:?}"),
                });
            }
            let usings = ast.decls.ids().filter(|&d| {
                matches!(ast.decls.get(d).kind(), DeclKind::Using | DeclKind::UsingEnum)
            });
            for (i, using) in usings.enumerate() {
                let Some(ctx) = ast.decls.get(using).ctx() else { continue };
                let ctx = ast.primary_context(ast.redecl_context(ctx));
                if !matches!(
                    ast.decls.get(ctx).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                    continue;
                }
                let remove = [(NsRef::Real(ctx), using)];
                let cf = NsCounterfactual { remove: &remove, ..NsCounterfactual::NONE };
                let sess = RequalSession::new(ast, fe.sm, pp, &cf);
                lines.push(format!("remove {i}: {:?}", answers(fe, &sess, row)));
            }
            out.insert(at, lines);
        }
    });
    out
}

/// Checks that both forms of `program` give each use the same facts, that
/// they do at both levels, and returns the route text and the owner in the
/// unedited session of each use of the `using enum` form.
#[track_caller]
fn same_as_twin(label: &str, program: &str) -> Vec<(String, String)> {
    let mut pinned = None;
    for compat in ["22", "19"] {
        let got = facts(program, Form::UsingEnum, compat);
        let twin = facts(program, Form::Twin, compat);
        assert!(!got.is_empty(), "c{compat} {label}: no use row");
        assert_eq!(got, twin, "c{compat} {label}: `using enum` against its twin");
        let owners = got
            .values()
            .map(|f| {
                let owner = f[1].split('"').nth(1).unwrap().to_owned();
                (f[0].clone(), owner)
            })
            .collect::<Vec<_>>();
        if let Some(first) = &pinned {
            assert_eq!(first, &owners, "{label}: levels differ");
        } else {
            pinned = Some(owners);
        }
    }
    pinned.unwrap()
}

/// The text of a complete, unambiguous set with the one route
/// `ord(scope [steps] UsingShadow found@line)`.
fn one(scope: &str, steps: &str, found: &str, line: u32) -> String {
    format!("Complete/0x1 ord({scope} [{steps}] UsingShadow {found}@{line})")
}

/// The reduced program of a tooling client.
#[test]
fn wp5587_client_program() {
    let src = "\
namespace legacy { enum class E { a = 4 }; using enum E; }
namespace legacy { int u() { return static_cast<int>(a); } }
int main() { return static_cast<int>(legacy::u()); }
";
    for compat in ["22", "19"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS, |fe| {
            let ast = fe.ast;
            let pp = fe.pp.record().unwrap();
            let rows = uses(fe, src);
            let row = rows[&(2, 54)];
            assert_eq!(routes_text(fe, row), one("legacy", "", "legacy::a", 1), "c{compat}");
            // The route finds the shadow, never the enumerator.
            let found = ast.written_refs.routes(row)[0].found;
            assert_eq!(ast.written_refs.get(row).found, Some(found));
            let using = ast.shadow_using(found).unwrap();
            assert_eq!(ast.decls.get(using).kind(), DeclKind::UsingEnum);
            // The introducer has no identity key, so no using-declaration
            // chain is reported for it (WP-5214).
            assert_eq!(
                using_declaration_routes(ast, fe.sm, row, None),
                UsingDeclarationRoutes::Unknown(UsingRouteUnknown::Unkeyable(using)),
                "c{compat}"
            );
            let sess = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            assert_eq!(owner_text(fe, sess.projected_ref_owner(row)), "legacy", "c{compat}");
            // The opening of the enumeration and the using-enum-declaration
            // moves, `legacy::u` stays.
            let first = named_openings(fe)[0];
            let acme = ast.symbols().intern("acme");
            let moved =
                RequalSession::with_retained_openings(ast, fe.sm, pp, &[first], acme, &[]).unwrap();
            assert_eq!(moved.projected_ref_owner(row), Ok(NsRef::New(0)), "c{compat}");
        });
    }
}

#[test]
fn wp5587_namespace_scope_positions_match_twin() {
    type Case = (&'static str, &'static str, Vec<(String, String)>);

    let legacy = || (one("legacy", "", "legacy::a", 2), "legacy".to_owned());
    let same = |uses: usize| vec![legacy(); uses];
    let cases: [Case; 9] = [
        (
            "same opening",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\n\
             int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
        (
            "another opening",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\n}\n\
             namespace legacy { int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
        (
            "nested namespace",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\n\
             namespace in { int u() { return static_cast<int>(a); } } }\n",
            same(1),
        ),
        (
            "member functions",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\n\
             struct C { int f() { return static_cast<int>(a); } int g(); }; }\n\
             int legacy::C::g() { return static_cast<int>(a); }\n",
            same(2),
        ),
        (
            "templates",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\n\
             template <class T> int t(T) { return static_cast<int>(a); }\n\
             template <class T> struct D { int m = static_cast<int>(a); }; }\n\
             int inst() { return legacy::t(1) + legacy::D<int>().m; }\n",
            same(2),
        ),
        (
            "linkage specification",
            "namespace legacy { enum class E { a = 4 }; extern \"C++\" {\n<<E>>\n}\n\
             int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
        (
            "class-scope scoped enumeration",
            "struct S { enum class E { a = 4 }; }; namespace legacy {\n<<S::E>>\n\
             int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
        (
            "class-scope unscoped enumeration",
            "struct S { enum E { a = 4 }; }; namespace legacy {\n<<S::E>>\n\
             int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
        (
            "enumeration of another namespace",
            "namespace ext { enum class E { a = 4 }; } namespace legacy {\n<<ext::E>>\n\
             int u() { return static_cast<int>(a); } }\n",
            same(1),
        ),
    ];
    for (label, program, want) in cases {
        assert_eq!(same_as_twin(label, program), want, "{label}");
    }
}

#[test]
fn wp5587_translation_unit_inline_and_block_scope_match_twin() {
    assert_eq!(
        same_as_twin(
            "translation unit",
            "enum class E { a = 1 };\n<<E>>\nint s = static_cast<int>(a);\n\
             namespace n { int t = static_cast<int>(a); }\n",
        ),
        vec![(one("::", "", "a", 2), "::".to_owned()); 2],
    );
    assert_eq!(
        same_as_twin(
            "inline namespace",
            "namespace ext { enum class E { a = 3 }; } namespace legacy { inline namespace v1 {\n\
             <<ext::E>>\n} int s = static_cast<int>(a); }\n",
        ),
        [(one("legacy", "inline:legacy::v1", "legacy::a", 2), "legacy::v1".to_owned())],
    );
    // Block scope: a route to the block's shadow, and no namespace owns it.
    for (label, program, holder) in [
        (
            "block",
            "namespace ext { enum class E { a = 3 }; } int f() {\n<<ext::E>>\n\
             { return static_cast<int>(a); } }\n",
            "f",
        ),
        (
            "block of a template",
            "namespace ext { enum class E { a = 3 }; } template <class T> int f(T) {\n<<ext::E>>\n\
             return static_cast<int>(a); }\nint i() { return f(1); }\n",
            "f",
        ),
    ] {
        assert_eq!(
            same_as_twin(label, program),
            [(one(holder, "", "a", 2), "NotNamespaceMember".to_owned())],
            "{label}"
        );
    }
}

/// Forms whose lookup finds something else, or several routes.
#[test]
fn wp5587_bounds_match_twin() {
    let direct = |scope: &str, found: &str, line: u32| {
        format!("Complete/0x1 ord({scope} [] Var {found}@{line})")
    };
    // The introduction after the use: the outer variable, in a template too.
    assert_eq!(
        same_as_twin(
            "after the use",
            "constexpr int a = 0; namespace legacy { enum class E { a = 4 };\n\
             int u() { return static_cast<int>(a); }\n\
             template <class T> int t(T) { return static_cast<int>(a); }\n<<E>>\n}\n\
             int inst() { return legacy::t(1); }\n",
        ),
        vec![(direct("::", "a", 1), "::".to_owned()); 2],
    );
    // Hidden by a namespace member, only after its point of declaration.
    assert_eq!(
        same_as_twin(
            "hidden by an inner declaration",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\nnamespace in {\n\
             int s = static_cast<int>(a);\nconstexpr int a = 0; int t = a; } }\n",
        ),
        [
            (one("legacy", "", "legacy::a", 2), "legacy".to_owned()),
            (direct("legacy::in", "legacy::in::a", 5), "legacy::in".to_owned()),
        ],
    );
    // A class of the same name in the namespace.
    assert_eq!(
        same_as_twin(
            "class of the same name",
            "namespace legacy { enum class E { a = 4 };\n<<E>>\nstruct a {};\n\
             int s = static_cast<int>(a); }\n",
        ),
        [(one("legacy", "", "legacy::a", 2), "legacy".to_owned())],
    );
    // The enumerator reached twice: two routes of different owners.
    let twice = same_as_twin(
        "twice through an inline namespace",
        "enum class E { a = 1 }; namespace legacy {\n<<E>>\ninline namespace v {\n<<E>>\n}\n\
         int s = static_cast<int>(a); }\n",
    );
    assert_eq!(twice.len(), 1);
    assert_eq!(twice[0].0.matches(" ord(").count(), 2, "{twice:?}");
    assert_eq!(twice[0].1, "QualifierUnstable");
    // Redeclared in two openings: each use has the latest shadow, and moving
    // one opening alone refuses.
    let redeclared = "enum class E { a = 1 };\nnamespace legacy {\n<<E>>\n\
                      int s = static_cast<int>(a); }\nnamespace legacy {\n<<E>>\n\
                      int t = static_cast<int>(a); }\n";
    assert_eq!(
        same_as_twin("redeclared", redeclared),
        [
            (one("legacy", "", "legacy::a", 3), "legacy".to_owned()),
            (one("legacy", "", "legacy::a", 6), "legacy".to_owned()),
        ],
    );
    for facts in facts(redeclared, Form::UsingEnum, "22").values() {
        for split in ["split 0: ", "split 1: "] {
            let line = facts.iter().find(|l| l.starts_with(split)).unwrap();
            assert!(line.contains("[\"QualifierUnstable\""), "{line}");
        }
    }
}

/// Only the enumeration, or only the introduction, moves.
#[test]
fn wp5587_partial_moves_follow_the_introduction() {
    let program = "namespace legacy { enum class E { a = 4 }; }\nnamespace legacy {\n<<E>>\n}\n\
                   namespace legacy { int u() { return static_cast<int>(a); } }\n";
    assert_eq!(
        same_as_twin("partial moves", program),
        [(one("legacy", "", "legacy::a", 3), "legacy".to_owned())],
    );
    for compat in ["22", "19"] {
        let src = written(program, Form::UsingEnum);
        Sources::new("", &src).check_with_args(compat, TARGET_ARGS, |fe| {
            let row = *uses(fe, program).values().next().unwrap();
            let acme = fe.ast.symbols().intern("acme");
            let owners: Vec<String> = named_openings(fe)
                .into_iter()
                .map(|open| {
                    let sess = RequalSession::with_retained_openings(
                        fe.ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &[open],
                        acme,
                        &[],
                    )
                    .unwrap();
                    owner_text(fe, sess.projected_ref_owner(row))
                })
                .collect();
            assert_eq!(owners, ["legacy", "new0", "legacy"], "c{compat}");
        });
    }
}

/// Class lookup finds a member `using enum` shadow: no route here.
#[test]
fn wp5587_class_member_introduction_records_no_route() {
    let src = "\
namespace ext { enum class E { a = 4 }; }
struct S { using enum ext::E; int f() { return static_cast<int>(a); } };
struct T : S { int g() { return static_cast<int>(a); } };
";
    for compat in ["22", "19"] {
        Sources::new("", src).check_with_args(compat, TARGET_ARGS, |fe| {
            let sess =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let rows = uses(fe, src);
            assert_eq!(rows.len(), 2);
            for row in rows.into_values() {
                assert_eq!(routes_text(fe, row), "NotInScope/0x0", "c{compat}");
                assert_eq!(
                    sess.projected_ref_owner(row),
                    Err(RequalReason::NotNamespaceMember),
                    "c{compat}"
                );
            }
        });
    }
}

/// The route sets of the uses of `a` in `src`, in the letters of
/// [`forms::FORMS`], next to the full text of each. A program that is
/// ill-formed keeps its rows.
fn form_routes(program: &str, form: Form, compat: &str) -> (Vec<String>, Vec<String>, u32) {
    let sources = Sources::new("", &written(program, form));
    let mut args: Vec<String> = TARGET_ARGS.iter().map(|s| (*s).to_owned()).collect();
    args.push("-fsyntax-only".to_owned());
    args.push(format!("-fclang-compat={compat}"));
    args.push(sources.0.join("main.cpp").to_string_lossy().into_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    let report = run_front_end("kiln++", &args, opts, |fe| {
        let refs = &fe.ast.written_refs;
        uses(fe, program)
            .into_values()
            .map(|row| {
                let letters: Vec<&str> = refs
                    .routes(row)
                    .iter()
                    .map(|r| if matches!(r.kind, RouteKind::Ordinary { .. }) { "o" } else { "q" })
                    .collect();
                let letters = match refs.route_state(row) {
                    RouteState::NotInScope => "-".to_owned(),
                    RouteState::Incomplete => "incomplete".to_owned(),
                    RouteState::Complete if letters.is_empty() => "none".to_owned(),
                    RouteState::Complete => letters.join("+"),
                };
                (letters, routes_text(fe, row))
            })
            .unzip()
    })
    .unwrap();
    let (letters, texts) = report.value.expect("the check ran");
    (letters, texts, report.errors)
}

/// Every form, ill-formed ones too: the routes of its uses and equality with
/// its twin.
#[test]
fn wp5587_every_form_matches_its_twin() {
    assert_eq!(forms::FORMS.len(), 42);
    for compat in ["22", "19"] {
        for &(name, want, program) in forms::FORMS {
            let (letters, got, errors) = form_routes(program, Form::UsingEnum, compat);
            assert_eq!(letters.join(" "), want, "c{compat} {name}");
            let (_, twin, twin_errors) = form_routes(program, Form::Twin, compat);
            assert_eq!(got, twin, "c{compat} {name}: `using enum` against its twin");
            // A member using-declaration that names an enumerator is
            // rejected in a class template, so that twin has an error more.
            if name != "r_class_template_member" {
                assert_eq!(errors, twin_errors, "c{compat} {name}: errors");
            }
        }
    }
}

/// An unscoped enumeration at block scope. The route finds the shadow of the
/// block, and the owner is the namespace the enumerator itself is a member of.
#[test]
fn wp5587_block_scope_unscoped_enumeration_matches_twin() {
    assert_eq!(
        same_as_twin(
            "unscoped enumeration in a block",
            "namespace ext { enum P { a = 3 }; } int f() {\n<<ext::P>>\n\
             { return a; } }\n",
        ),
        [(one("f", "", "a", 2), "ext".to_owned())],
    );
}

/// A row without a route set, as a precompiled header or a module image of an
/// older build restores it: missing evidence, never a complete set that no
/// route is in.
#[test]
fn wp5587_row_without_a_route_set_is_refused() {
    let src = "\
namespace legacy { enum class E { a = 4 }; using enum E; }
namespace other { using namespace legacy; }
namespace legacy { int u() { return static_cast<int>(a); } }
";
    let sm = kiln_source::SourceManager::new();
    let fid = sm.add_virtual("main.cpp", src.to_owned()).expect("file");
    let interner = std::sync::Arc::new(kiln_source::symbol::Interner::new());
    let sink = kiln_diag::MemorySink::new();
    let engine = kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink);
    let target =
        kiln_sema::target::Target::from_triple("x86_64-unknown-linux-gnu").expect("target");
    let popts = kiln_parse::ParseOptions {
        std: kiln_lex::Std::Cxx20,
        written_refs: true,
        ..kiln_parse::ParseOptions::default()
    };
    let mut pp_opts = kiln_pp::PpOptions::new(kiln_lex::Std::Cxx20);
    pp_opts.pp_record = true;
    let mut pp = kiln_pp::Preprocessor::new(&sm, &engine, &interner, pp_opts);
    pp.enter_main_file(fid);
    let (mut sema, pp) = kiln_parse::parse_preprocessed_retained(
        pp,
        std::sync::Arc::clone(&interner),
        &engine,
        target,
        &popts,
        kiln_parse::ConstexprLimits::default(),
        None,
    );
    assert_eq!(engine.error_count(), 0);
    let row = {
        let refs = &sema.ast.written_refs;
        refs.iter()
            .find(|(_, r)| r.role == RefRole::Expr && sm.span_text(r.range) == Some("a"))
            .map(|(id, _)| id)
            .unwrap()
    };
    let owner = |ast: &kiln_ast::Ast| {
        let sess = RequalSession::new(ast, &sm, pp.record().unwrap(), &NsCounterfactual::NONE);
        (sess.projected_ref_owner(row), projected_respell_target(&sess, row, 0))
    };
    assert_eq!(sema.ast.written_refs.route_state(row), RouteState::Complete);
    assert_eq!(sema.ast.written_refs.routes(row).len(), 1);
    let (projected, target) = owner(&sema.ast);
    assert!(matches!(projected, Ok(NsRef::Real(_))), "{projected:?}");
    assert_eq!(target, projected);

    sema.ast.written_refs.clear_routes(row);
    let ast = &sema.ast;
    assert_eq!(ast.written_refs.route_state(row), RouteState::NotInScope);
    assert!(!ast.written_refs.routes_complete(row));
    let (projected, target) = owner(ast);
    assert_eq!(projected, Err(RequalReason::NotNamespaceMember));
    assert_eq!(target, Err(RequalReason::NotNamespaceMember));
    assert_eq!(
        using_declaration_routes(ast, &sm, row, None),
        UsingDeclarationRoutes::Unknown(UsingRouteUnknown::MissingOrigin),
    );
}

/// The components of `ns` from the translation unit, unnamed ones left out.
fn ns_path(ast: &kiln_ast::Ast, ns: DeclId) -> Vec<Symbol> {
    let mut out = Vec::new();
    let mut cur = Some(ns);
    while let Some(d) = cur {
        out.extend(ast.decls.get(d).name().as_ident());
        cur = ast.decls.get(d).ctx();
    }
    out.reverse();
    out
}

/// The translation unit and every namespace, once each.
fn all_targets(ast: &kiln_ast::Ast) -> Vec<DeclId> {
    let mut out = vec![ast.primary_context(ast.tu)];
    for d in ast.namespace_defs() {
        let ns = ast.primary_context(d.decl);
        if !out.contains(&ns) {
            out.push(ns);
        }
    }
    out
}

/// What the three queries that take a target answer for `row`: each target of
/// `targets`, rooted and unrooted, each number of replaced components, and as
/// the written path each target's full path and its last component.
fn direct_answers(
    fe: &FrontEnd<'_, '_>,
    sess: &RequalSession<'_, '_>,
    row: WrittenRefId,
    targets: &[DeclId],
) -> Vec<(String, String)> {
    let ast = fe.ast;
    let text = |path: &[Symbol]| {
        path.iter().map(|&s| ast.symbols().as_str(s)).collect::<Vec<_>>().join("::")
    };
    let mut written: Vec<Vec<Symbol>> = Vec::new();
    for &ns in targets {
        let full = ns_path(ast, ns);
        let last: Vec<Symbol> = full.last().copied().into_iter().collect();
        for path in [full, last] {
            if !path.is_empty() && !written.contains(&path) {
                written.push(path);
            }
        }
    }
    let answer = |r: Result<Vec<Symbol>, RequalReason>| match r {
        Ok(path) => format!("Ok({})", text(&path)),
        Err(e) => format!("{e:?}"),
    };
    let mut out = Vec::new();
    for &ns in targets {
        let (name, target) = (name_of(fe, ns), NsRef::Real(ns));
        for rooted in [false, true] {
            let at = format!("{name}{}", if rooted { " rooted" } else { "" });
            out.push((
                format!("requal {at}"),
                answer(requal_admissible(sess, row, target, rooted)),
            ));
            for replaced in [0, 1] {
                out.push((
                    format!("respell/{replaced} {at}"),
                    answer(respell_admissible(sess, row, replaced, target, rooted)),
                ));
                for path in &written {
                    let r = respell_admissible_written(sess, row, replaced, target, path, rooted);
                    out.push((
                        format!("written/{replaced} {at} as {}", text(path)),
                        answer(r.map(|()| Vec::new())),
                    ));
                }
            }
        }
    }
    out
}

/// Runs `check` on `program` in `form`, ill-formed or not.
fn with_form<T: Send>(
    program: &str,
    form: Form,
    compat: &str,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> T {
    let sources = Sources::new("", &written(program, form));
    let mut args: Vec<String> = TARGET_ARGS.iter().map(|s| (*s).to_owned()).collect();
    args.push("-fsyntax-only".to_owned());
    args.push(format!("-fclang-compat={compat}"));
    args.push(sources.0.join("main.cpp").to_string_lossy().into_owned());
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.pp_record_scope = kiln_pp::PpRecordScope::Full;
    opts.token_table = true;
    opts.record_lookups = true;
    run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap().value.expect("the check ran")
}

/// The answers of [`direct_answers`] for each use of `program`: in the
/// unedited session, with each named namespace renamed and with each opening
/// split off by itself.
fn direct_facts(program: &str, form: Form, compat: &str) -> Vec<(String, Vec<(String, String)>)> {
    with_form(program, form, compat, |fe| {
        let ast = fe.ast;
        let pp = fe.pp.record().unwrap();
        let acme = ast.symbols().intern("acme");
        let acme_path = [acme];
        let targets = all_targets(ast);
        let mut out = Vec::new();
        for ((line, col), row) in uses(fe, program) {
            let none = RequalSession::new(ast, fe.sm, pp, &NsCounterfactual::NONE);
            out.push((format!("{line}:{col} unedited"), direct_answers(fe, &none, row, &targets)));
            for &ns in &targets[1..] {
                if ast.decls.get(ns).name().as_ident().is_none() {
                    continue;
                }
                let rename_ns = [(ns, &acme_path[..])];
                let cf = NsCounterfactual { rename_ns: &rename_ns, ..NsCounterfactual::NONE };
                let sess = RequalSession::new(ast, fe.sm, pp, &cf);
                out.push((
                    format!("{line}:{col} rename {}", name_of(fe, ns)),
                    direct_answers(fe, &sess, row, &targets),
                ));
            }
            for (i, open) in named_openings(fe).into_iter().enumerate() {
                let split =
                    RequalSession::with_retained_openings(ast, fe.sm, pp, &[open], acme, &[]);
                out.push((
                    format!("{line}:{col} split {i}"),
                    match split {
                        Ok(sess) => direct_answers(fe, &sess, row, &targets),
                        Err(e) => vec![("no session".to_owned(), format!("{e:?}"))],
                    },
                ));
            }
        }
        out
    })
}

/// `requal_admissible`, `respell_admissible` and `respell_admissible_written`
/// answer for a use as for its twin: every form, target, rootedness and
/// written path.
#[test]
fn wp5587_direct_queries_match_twin() {
    for compat in ["22", "19"] {
        for &(name, _, program) in forms::FORMS {
            let got = direct_facts(program, Form::UsingEnum, compat);
            assert!(!got.is_empty(), "c{compat} {name}: no use row");
            let twin = direct_facts(program, Form::Twin, compat);
            assert_eq!(got, twin, "c{compat} {name}: `using enum` against its twin");
        }
    }
}

/// The answers of one session, grouped by answer in order of appearance. A
/// replaced component is always refused: the uses have no qualifier.
fn grouped(label: &str, answers: &[(String, String)]) -> Vec<String> {
    let mut groups: Vec<(&str, Vec<&str>)> = Vec::new();
    for (query, answer) in answers {
        if query.contains("/1 ") {
            assert_eq!(answer, "UnsupportedForm", "{label}: {query}");
            continue;
        }
        match groups.iter_mut().find(|(a, _)| a == answer) {
            Some((_, queries)) => queries.push(query),
            None => groups.push((answer, vec![query])),
        }
    }
    if let [(answer, _)] = groups[..] {
        return vec![format!("{label}: all {answer}")];
    }
    groups.iter().map(|(a, queries)| format!("{label}: {a}: {}", queries.join(", "))).collect()
}

/// The inline namespace introduces the enumerator first: its key is not the
/// first of the found set, so a set reduced to one key per entity loses it.
const INLINE_FIRST: &str = r"
namespace e { enum class E { a = 4 }; }
namespace l { inline namespace v {
<<e::E>>
}
int u() { return static_cast<int>(a); } }
namespace l {
<<e::E>>
int w() { return static_cast<int>(a); } }
int main() { return l::u() - 4 + l::w() - 4; }
";

/// A block-scope using-directive comes before the use. Lookup by position
/// refuses there, so without a route set every answer is `NoEvidence`.
const AFTER_DIRECTIVE: &str = r"
namespace o { int z; }
namespace f { enum class E { a = 4 };
<<E>>
}
namespace f { int g() { using namespace o; return static_cast<int>(a); } }
int main() { return f::g() - 4; }
";

/// The same answers written out for the forms in which a route set changes
/// them, so that a change of both twins together shows.
#[test]
fn wp5587_direct_queries_literal_answers() {
    let cases: [(&str, &[&str]); 6] = [
        // Two shadows of one enumerator, in a namespace and in its inline one.
        ("r_same_enum_inline_two", &["8:26 unedited: all QualifierUnstable"]),
        ("inline_first", &["9:35 unedited: all QualifierUnstable"]),
        // The recorded route answers `Ok` for the rooted namespace.
        (
            "after_directive",
            &[
                "6:68 unedited: NoEvidence: requal ::, respell/0 ::, written/0 :: as o, written/0 :: as f, requal o, respell/0 o, written/0 o as o, written/0 o as f, requal f, respell/0 f, written/0 f as o, written/0 f as f",
                "6:68 unedited: QualifierUnstable: requal :: rooted, respell/0 :: rooted, written/0 :: rooted as o, written/0 :: rooted as f, requal o rooted, respell/0 o rooted, written/0 o rooted as o, written/0 o rooted as f, written/0 f rooted as o",
                "6:68 unedited: Ok(f): requal f rooted, respell/0 f rooted",
                "6:68 unedited: Ok(): written/0 f rooted as f",
            ],
        ),
        // Introduced again in a later opening: the first use, then the second.
        (
            "r_redeclared",
            &[
                "4:35 unedited: NoEvidence: requal ::, respell/0 ::, written/0 :: as legacy, written/0 :: rooted as legacy, requal legacy, respell/0 legacy, written/0 legacy as legacy, requal legacy rooted, respell/0 legacy rooted, written/0 legacy rooted as legacy",
                "4:35 unedited: QualifierUnstable: requal :: rooted, respell/0 :: rooted",
                "4:35 rename legacy: NoEvidence: requal ::, respell/0 ::, requal legacy, respell/0 legacy, requal legacy rooted, respell/0 legacy rooted",
                "4:35 rename legacy: QualifierUnstable: written/0 :: as legacy, requal :: rooted, respell/0 :: rooted, written/0 :: rooted as legacy, written/0 legacy as legacy, written/0 legacy rooted as legacy",
                "4:35 split 0: NoEvidence: requal ::, respell/0 ::",
                "4:35 split 0: QualifierUnstable: written/0 :: as legacy, requal :: rooted, respell/0 :: rooted, written/0 :: rooted as legacy, requal legacy, respell/0 legacy, written/0 legacy as legacy, requal legacy rooted, respell/0 legacy rooted, written/0 legacy rooted as legacy",
                "7:35 unedited: Ok(): requal ::, respell/0 ::, written/0 legacy as legacy, written/0 legacy rooted as legacy",
                "7:35 unedited: QualifierUnstable: written/0 :: as legacy, requal :: rooted, respell/0 :: rooted, written/0 :: rooted as legacy",
                "7:35 unedited: Ok(legacy): requal legacy, respell/0 legacy, requal legacy rooted, respell/0 legacy rooted",
                "7:35 rename legacy: NoEvidence: requal ::, respell/0 ::, requal legacy, respell/0 legacy, requal legacy rooted, respell/0 legacy rooted",
                "7:35 rename legacy: QualifierUnstable: written/0 :: as legacy, requal :: rooted, respell/0 :: rooted, written/0 :: rooted as legacy, written/0 legacy as legacy, written/0 legacy rooted as legacy",
                "7:35 split 0: NoEvidence: requal ::, respell/0 ::, written/0 :: as legacy, written/0 :: rooted as legacy, requal legacy, respell/0 legacy, written/0 legacy as legacy, requal legacy rooted, respell/0 legacy rooted, written/0 legacy rooted as legacy",
                "7:35 split 0: QualifierUnstable: requal :: rooted, respell/0 :: rooted",
            ],
        ),
        // A scoped enumeration at block scope.
        (
            "block",
            &[
                "5:25 unedited: NoEvidence: requal ::, respell/0 ::",
                "5:25 unedited: QualifierUnstable: written/0 :: as ext, requal :: rooted, respell/0 :: rooted, written/0 :: rooted as ext, requal ext, respell/0 ext, written/0 ext as ext, requal ext rooted, respell/0 ext rooted, written/0 ext rooted as ext",
            ],
        ),
        // Ill-formed: a member of the same name declared after the introduction.
        ("r_real_member_after", &["6:26 unedited: all NoEvidence"]),
    ];
    for (name, want) in cases {
        let program = match name {
            "inline_first" => INLINE_FIRST,
            "after_directive" => AFTER_DIRECTIVE,
            _ => forms::FORMS.iter().find(|f| f.0 == name).unwrap().2,
        };
        let sessions: Vec<&str> = want.iter().map(|l| l.split(": ").next().unwrap()).collect();
        for compat in ["22", "19"] {
            for form in [Form::UsingEnum, Form::Twin] {
                let got: Vec<String> = direct_facts(program, form, compat)
                    .iter()
                    .filter(|(label, _)| sessions.contains(&label.as_str()))
                    .flat_map(|(label, answers)| grouped(label, answers))
                    .collect();
                assert_eq!(got, want, "c{compat} {name} {form:?}");
            }
        }
    }
}
