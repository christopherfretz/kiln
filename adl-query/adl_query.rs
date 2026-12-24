//! WP-5768, the question before the rule: does qualifying a call that
//! argument-dependent lookup resolved certify a spelling that sees an older
//! declaration of the selected function? A using-shadow names the
//! declaration that was visible at its using-declaration.

#![forbid(unsafe_code)]

use kiln_ast::names::DeclName;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_ast::{Ast, DeclId};
use kiln_driver::front_end::{FrontEnd, FrontEndOptions, run_front_end};
use kiln_driver::{
    RequalReason, RequalSession, requal_admissible, respell_admissible, respell_admissible_written,
};
use kiln_source::symbol::Symbol;

/// Parses `src`; the error text, or what `check` returns.
fn parse<T: Send>(
    src: &str,
    compat: u8,
    check: impl FnOnce(&FrontEnd<'_, '_>) -> T + Send,
) -> Result<T, String> {
    let dir = std::env::temp_dir().join(format!("kiln-wp5768-adl-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("test.cpp");
    std::fs::write(&path, src).unwrap();
    let mut opts = FrontEndOptions::default();
    opts.written_refs = true;
    opts.decl_extents = true;
    opts.pp_record = true;
    opts.record_lookups = true;
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fclang-compat={compat}"),
        path.to_str().unwrap().to_owned(),
    ];
    let report = run_front_end("kiln++", &args, opts, |fe| check(fe)).unwrap();
    if report.errors != 0 {
        return Err(format!("{:?}", report.first_error));
    }
    Ok(report.value.expect("no translation unit"))
}

fn ns(ast: &Ast, name: &str) -> DeclId {
    if name.is_empty() {
        return ast.tu;
    }
    let name = DeclName::ident(ast.symbols().intern(name));
    ast.first(ast.lookup_local(ast.tu, name).single().expect("one namespace"))
}

fn spell(ast: &Ast, rooted: bool, path: &[Symbol]) -> String {
    let mut out = if rooted { "::".to_owned() } else { String::new() };
    for &part in path {
        out.push_str(ast.symbols().as_str(part));
        out.push_str("::");
    }
    out
}

/// The answers to every direct query that puts the qualifier `target`
/// before the name at `at`: query name, whether rooted, and the spelling.
fn answers(
    fe: &FrontEnd<'_, '_>,
    at: usize,
    target: &str,
) -> Vec<(String, Result<String, RequalReason>)> {
    let ast = fe.ast;
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(at).unwrap());
    let row = ast
        .written_refs
        .iter()
        .find_map(|(id, r)| {
            (r.role == RefRole::Expr && fe.sm.expansion_loc(r.range.lo) == loc).then_some(id)
        })
        .expect("the use's row");
    let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let to = NsRef::Real(ns(ast, target));
    let written: Vec<_> =
        if target.is_empty() { vec![] } else { vec![ast.symbols().intern(target)] };
    let mut out = Vec::new();
    for rooted in [true, false] {
        let form = if rooted { "rooted" } else { "unrooted" };
        out.push((
            format!("requal_admissible {form}"),
            requal_admissible(&session, row, to, rooted).map(|p| spell(ast, rooted, &p)),
        ));
        out.push((
            format!("respell_admissible {form}"),
            respell_admissible(&session, row, 0, to, rooted).map(|p| spell(ast, rooted, &p)),
        ));
        out.push((
            format!("respell_admissible_written {form}"),
            respell_admissible_written(&session, row, 0, to, &written, rooted)
                .map(|()| spell(ast, rooted, &written)),
        ));
    }
    out
}

/// One program: `@` marks the use, `targets` the namespaces to qualify into.
struct Case {
    name: &'static str,
    src: &'static str,
    targets: &'static [&'static str],
}

const CASES: &[Case] = &[
    // The question: `f(p::T{})` is 1, `q::f(p::T{})` is 2.
    Case {
        name: "default_argument_after_the_shadow",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int) { return 1; }\n",
            "template<class... A> constexpr int f(T, A...) { return 2; } }\n",
            "namespace q { using p::f; }\n",
            "namespace p { constexpr int f(T, int = 5); }\n",
            "static_assert(@f(p::T{}) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    // The shadow's set holds the selected function alone.
    Case {
        name: "only_function_default_argument_after_the_shadow",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int) { return 1; } }\n",
            "namespace q { using p::f; }\n",
            "namespace p { constexpr int f(T, int = 5); }\n",
            "static_assert(@f(p::T{}) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    Case {
        name: "only_function_default_argument_before_the_shadow",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int) { return 1; } }\n",
            "namespace p { constexpr int f(T, int = 5); }\n",
            "namespace q { using p::f; }\n",
            "static_assert(@f(p::T{}) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    // Both namespaces are associated.
    Case {
        name: "both_associated_default_argument_after_the_shadow",
        src: concat!(
            "namespace q { struct U {}; }\n",
            "namespace p { struct T {}; constexpr int f(T, q::U, int) { return 1; } }\n",
            "namespace q { using p::f;\n",
            "template<class... A> constexpr int f(p::T, U, A...) { return 2; } }\n",
            "namespace p { constexpr int f(T, q::U, int = 5); }\n",
            "static_assert(@f(p::T{}, q::U{}) == 1);\n",
        ),
        targets: &["q"],
    },
    Case {
        name: "both_associated_default_argument_before_the_shadow",
        src: concat!(
            "namespace q { struct U {}; }\n",
            "namespace p { struct T {}; constexpr int f(T, q::U, int) { return 1; } }\n",
            "namespace p { constexpr int f(T, q::U, int = 5); }\n",
            "namespace q { using p::f;\n",
            "template<class... A> constexpr int f(p::T, U, A...) { return 2; } }\n",
            "static_assert(@f(p::T{}, q::U{}) == 1);\n",
        ),
        targets: &["q"],
    },
    // Control: the shadow comes after the redeclaration.
    Case {
        name: "default_argument_before_the_shadow",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int) { return 1; }\n",
            "template<class... A> constexpr int f(T, A...) { return 2; } }\n",
            "namespace p { constexpr int f(T, int = 5); }\n",
            "namespace q { using p::f; }\n",
            "static_assert(@f(p::T{}) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    // Control: a later redeclaration that adds nothing.
    Case {
        name: "plain_redeclaration_after_the_shadow",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int = 5) { return 1; }\n",
            "template<class... A> constexpr int f(T, A...) { return 2; } }\n",
            "namespace q { using p::f; }\n",
            "namespace p { constexpr int f(T, int); }\n",
            "static_assert(@f(p::T{}) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    // The other direction: the unqualified call goes through the old shadow.
    Case {
        name: "old_shadow_found_by_ordinary_lookup",
        src: concat!(
            "namespace p { struct T {}; constexpr int f(T, int) { return 1; }\n",
            "template<class... A> constexpr int f(T, A...) { return 2; } }\n",
            "using p::f;\n",
            "namespace p { constexpr int f(T, int = 5); }\n",
            "static_assert(@f(p::T{}) == 2);\n",
        ),
        targets: &["", "p"],
    },
    // A default template argument.
    Case {
        name: "default_template_argument_after_the_shadow",
        src: concat!(
            "namespace p { struct T {};\n",
            "template<class U, class V> constexpr int f(T, U) { return 1; }\n",
            "constexpr int f(T, ...) { return 2; } }\n",
            "namespace q { using p::f; }\n",
            "namespace p { template<class U, class V = int> constexpr int f(T, U); }\n",
            "static_assert(@f(p::T{}, 0) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    // The same without argument-dependent lookup.
    Case {
        name: "ordinary_call_default_argument",
        src: concat!(
            "namespace p { constexpr int f(int, int) { return 1; }\n",
            "constexpr int f(long) { return 2; } }\n",
            "namespace q { using p::f; }\n",
            "namespace p { constexpr int f(int, int = 5); }\n",
            "using p::f;\n",
            "static_assert(@f(0) == 1);\n",
        ),
        targets: &["q", "p"],
    },
    Case {
        name: "array_bound_after_the_shadow",
        src: concat!(
            "namespace p { extern int x[]; }\n",
            "namespace q { using p::x; }\n",
            "namespace p { extern int x[3]; }\n",
            "using p::x;\n",
            "static_assert(sizeof(@x) == 3 * sizeof(int));\n",
        ),
        targets: &["q", "p"],
    },
];

/// Every `Ok` is checked against the program it certifies: the edited text
/// must compile, so its assertion must still hold.
#[test]
fn an_admitted_qualifier_keeps_the_assertion() {
    let mut wrong = Vec::new();
    for compat in [22, 19] {
        for case in CASES {
            let at = case.src.find('@').unwrap();
            let src = case.src.replace('@', "");
            for target in case.targets {
                let found = match parse(&src, compat, |fe| answers(fe, at, target)) {
                    Ok(found) => found,
                    Err(error) => {
                        println!("{compat} {} INVALID {error}", case.name);
                        wrong.push(format!("{compat} {}: invalid program", case.name));
                        break;
                    }
                };
                for (query, answer) in found {
                    let line = format!("{compat} {} -> `{target}` {query}: {answer:?}", case.name);
                    let verdict = match &answer {
                        Err(_) => "refused".to_owned(),
                        Ok(spelling) => {
                            let edited = case.src.replace('@', spelling);
                            match parse(&edited, compat, |_| ()) {
                                Ok(()) => "right".to_owned(),
                                Err(error) => {
                                    wrong.push(line.clone());
                                    format!("WRONG: {error}")
                                }
                            }
                        }
                    };
                    println!("{line} {verdict}");
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}
