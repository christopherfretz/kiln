//! WP-6279: a shorter spelling of an elaborated-type-specifier's name is
//! refused when its lookup finds a typedef-name or a type template, instead
//! of the tag or beside it ([basic.lookup.elab]/1, [dcl.type.elab]/2). GCC
//! compiles the `SILENT` texts to another type without a warning.

use kiln_driver::respell_admissible_written;

use super::*;

/// One source, whose `@` is `struct a::S`, and its shorter spellings.
struct Case {
    text: &'static str,
    /// Per spelling its target, `::` in front when rooted: `b` for `b::S`.
    targets: &'static [&'static str],
}

const CLASS: &str = "namespace a { struct S { int v; }; }\n";

/// Accepted by GCC 13, 14 and 16.1 as another type.
const SILENT: &[Case] = &[
    Case {
        text: "namespace b { using namespace a; namespace { typedef int S; } }\n\
               int f() { @ *p = nullptr; return !p; }\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace b { typedef int S; }\nusing namespace a; using namespace b;\n\
               int f() { @ *p = nullptr; return !p; }\n",
        targets: &["", "::"],
    },
    Case {
        text: "namespace b { template<class T> struct S {}; }\n\
               using namespace a; using namespace b;\n\
               int f() { @ *p = nullptr; return !p; }\n",
        targets: &["", "::"],
    },
    Case {
        text: "namespace b { typedef int S; }\n\
               namespace n { using namespace a; using namespace b; }\n\
               int f() { @ *p = nullptr; return !p; }\n",
        targets: &["n", "::n"],
    },
    Case {
        text: "namespace a { namespace n { template<class T> using S = a::S;\n\
               int f() { @ *p = nullptr; return !p; } } }\n",
        targets: &[""],
    },
];

/// Rejected by every compiler.
const LOUD: &[Case] = &[
    Case {
        text: "namespace b { using namespace a; typedef int S; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace b { using namespace a; typedef a::S S; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace b { using namespace a; template<class T> struct S {}; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace b { typedef int S; }\nusing namespace a; using namespace b;\n@ *p;\n",
        targets: &["", "::"],
    },
    // The nearer typedef hides two tags, which alone would be ambiguous.
    Case {
        text: "namespace b { struct S {}; }\nusing namespace a; using namespace b;\n\
               namespace m { typedef int S; @ *p; }\n",
        targets: &["", "m", "::m"],
    },
    Case {
        text: "namespace b { struct S {}; }\nusing namespace a; using namespace b;\n\
               int f() { typedef int S; @ *p = nullptr; return !p; }\n",
        targets: &["", "::"],
    },
    Case { text: "namespace a { namespace n { typedef a::S S; @ *p; } }\n", targets: &[""] },
    Case {
        text: "namespace a { int f() { using S = int; @ *p = nullptr; return !p; } }\n",
        targets: &[""],
    },
];

/// Accepted by every compiler as the same class.
const VALID: &[Case] = &[
    Case { text: "namespace b { using namespace a; }\n@ *p;\n", targets: &["b", "::b"] },
    Case {
        text: "namespace b { using namespace a; int S(int); }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace b { using namespace a; extern int S; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case {
        text: "namespace a { typedef struct S S; }\nnamespace b { using namespace a; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case { text: "namespace a { typedef struct S S; namespace n { @ *p; } }\n", targets: &[""] },
    Case {
        text: "namespace a { namespace n { int S(int); int f() { @ *p = nullptr; return !p; } } }\n",
        targets: &[""],
    },
    Case { text: "using namespace a;\n@ *p;\n", targets: &["", "::"] },
];

/// Every shortened spelling of each case with its answers.
fn answers(cases: &[Case]) -> Vec<(String, Result<(), RequalReason>)> {
    let mut out = Vec::new();
    for case in cases {
        let src = format!("{CLASS}{}", case.text.replace('@', "struct a::S"));
        let at = src.rfind("struct a::S *p").unwrap() + "struct a::".len();
        parse(&src, |fe, _, _| {
            let session =
                RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, at, RefRole::Type);
            for target in case.targets {
                let rooted = target.starts_with("::");
                let path = target.trim_start_matches("::");
                let parts: Vec<&str> = path.split_terminator("::").collect();
                let scope = NsRef::Real(ns(fe.ast, &parts));
                let written: Vec<Symbol> =
                    parts.iter().map(|part| fe.ast.symbols().intern(part)).collect();
                let spelling = format!("{src}  as `struct {}S`", spell(fe.ast, &written, rooted));
                let respelled = respell_admissible(&session, id, 1, scope, rooted);
                if let Ok(proposed) = &respelled {
                    assert_eq!(*proposed, written, "{spelling}");
                }
                out.push((format!("{spelling}: respell"), respelled.map(drop)));
                if !written.is_empty() {
                    let answer =
                        respell_admissible_written(&session, id, 1, scope, &written, rooted);
                    out.push((format!("{spelling}: written"), answer));
                }
            }
        });
    }
    out
}

#[test]
fn wp6279_a_type_name_in_the_way_of_a_tag_refuses_the_spelling() {
    let wrong: Vec<_> = answers(SILENT)
        .into_iter()
        .chain(answers(LOUD))
        .filter(|(_, answer)| answer.is_ok())
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn wp6279_a_non_type_name_or_the_tags_own_typedef_refuses_nothing() {
    let wrong: Vec<_> = answers(VALID).into_iter().filter(|(_, answer)| answer.is_err()).collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// A plain move of namespace `legacy` to `acme`: `struct legacy::S` finds the
/// class through a using-directive, `struct acme::S` also the typedef of
/// another nominated namespace.
#[test]
fn wp6279_a_namespace_move_beside_a_nominated_typedef_is_refused() {
    let class = "namespace legacy { namespace v1 { struct S { int v; }; } using namespace v1; }\n";
    let user = "int main() { struct legacy::S *p = nullptr; return !p; }\n";
    for (other, valid) in [
        ("", true),
        ("namespace acme { namespace { int S(int); } }\n", true),
        ("namespace acme { namespace { typedef int S; } }\n", false),
        ("namespace acme { inline namespace i { typedef int S; } }\n", false),
        ("namespace acme { namespace i { typedef int S; } using namespace i; }\n", false),
        ("namespace acme { typedef int S; }\n", false),
    ] {
        for src in [format!("{class}{other}{user}"), format!("{other}{class}{user}")] {
            let at = src.find("legacy::S").unwrap() + "legacy::".len();
            parse(&src, |fe, _, _| {
                let legacy = ns(fe.ast, &["legacy"]);
                let acme = [fe.ast.symbols().intern("acme")];
                let rename = [(legacy, &acme[..])];
                let cf = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
                let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
                let id = row(fe, at, RefRole::Type);
                for rooted in [false, true] {
                    let target = NsRef::Real(legacy);
                    let respelled = respell_admissible(&session, id, 1, target, rooted);
                    let written =
                        respell_admissible_written(&session, id, 1, target, &acme, rooted);
                    assert_eq!(respelled.is_ok(), valid, "{respelled:?} rooted {rooted}\n{src}");
                    assert_eq!(written.is_ok(), valid, "{written:?} rooted {rooted}\n{src}");
                }
            });
        }
    }
}
