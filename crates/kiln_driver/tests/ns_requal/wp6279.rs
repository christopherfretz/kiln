//! WP-6279: a shorter spelling of an elaborated-type-specifier's name is
//! refused when its lookup finds a typedef-name or a type template, instead
//! of the tag or beside it ([basic.lookup.elab]/1, [dcl.type.elab]/2). GCC
//! compiles the `SILENT` texts to another type without a warning.

use std::process::Command;

use kiln_driver::{KeptLookupCandidate, KeptQualifiedRefWitness, respell_admissible_written};

use super::*;

/// A source with a type `a::S`: `#` is a tag keyword, `@` a use of
/// `a::S` with that keyword, which has shorter spellings.
struct Case {
    text: &'static str,
    /// Per spelling its target, `::` in front when rooted: `b` for `b::S`.
    targets: &'static [&'static str],
}

/// The tag keywords, each with a definition of `S`.
const TAGS: [(&str, &str); 4] = [
    ("struct", "struct S { int v; };"),
    ("class", "class S { int v; };"),
    ("union", "union S { int v; };"),
    ("enum", "enum S { e0 };"),
];

/// Rejected by clang and kiln. With a class key, GCC 13, 14 and 16.1 accept at
/// least one spelling of each and take another type.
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
    // A typedef of the class in another nominated namespace.
    Case {
        text: "namespace b { typedef a::S S; }\n\
               namespace c { using namespace a; using namespace b; }\n@ *p;\n",
        targets: &["c", "::c"],
    },
    Case { text: "namespace { typedef a::S S; }\nusing namespace a;\n@ *p;\n", targets: &["::"] },
    // A typedef of another class beside the class.
    Case {
        text: "using namespace a;\ntypedef struct { int q; } S;\n@ *p;\n",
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
    // The using-declaration names the typedef-name, not the class.
    Case {
        text: "namespace d { using a::S; typedef a::S S; }\n\
               int f() { using d::S; @ *p = nullptr; return !p; }\n",
        targets: &["", "::"],
    },
];

/// Accepted by every compiler as the same type.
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
        text: "namespace a { typedef # S S; }\nnamespace b { using namespace a; }\n@ *p;\n",
        targets: &["b", "::b"],
    },
    Case { text: "namespace a { typedef # S S; namespace n { @ *p; } }\n", targets: &[""] },
    Case {
        text: "namespace a { namespace n { int S(int); int f() { @ *p = nullptr; return !p; } } }\n",
        targets: &[""],
    },
    Case { text: "using namespace a;\n@ *p;\n", targets: &["", "::"] },
];

/// A typedef-name found beside the very type it designates. Clang and kiln
/// accept; GCC refuses some of the typedef-names of another scope.
const ONE_TYPE: &[Case] = &[
    Case {
        text: "inline namespace i { using S = a::S; }\nusing namespace a;\nextern @ *p;\n",
        targets: &[""],
    },
    Case {
        text: "namespace { typedef a::S S; }\nusing namespace a;\nextern @ *p;\n",
        targets: &[""],
    },
    Case {
        text: "namespace n { using namespace a; typedef a::S S; }\n\
               using namespace n;\nextern @ *p;\n",
        targets: &[""],
    },
    Case { text: "typedef a::S S;\nusing namespace a;\nextern @ *p;\n", targets: &[""] },
    // One nominated namespace has both names, or a second one has them too.
    Case {
        text: "namespace a { inline namespace i { typedef a::S S; } }\n\
               namespace c { using namespace a; }\nextern @ *p;\n",
        targets: &["c", "::c"],
    },
    Case {
        text: "namespace a { inline namespace i { using S = a::S; } }\n\
               namespace d { using namespace a; }\n\
               namespace c { using namespace a; using namespace d; }\nextern @ *p;\n",
        targets: &["c", "::c", "d"],
    },
];

/// The levels of kiln and the clang version of each.
const LEVELS: [u8; 2] = [22, 19];

/// Whether kiln, at both levels, and clang, where installed, accept `src`.
/// They must agree.
fn compiles(src: &str) -> bool {
    let scratch = Scratch::new();
    let path = scratch.write("edited.cpp", src);
    let mut verdicts = Vec::new();
    for level in LEVELS {
        let compat = format!("-fclang-compat={level}");
        let args = ["-std=c++20", "-fsyntax-only", &compat, path.to_str().unwrap()];
        let report = run_front_end("kiln++", &args.map(str::to_owned), options(), |_| {}).unwrap();
        verdicts.push((format!("kiln {level}"), report.errors == 0));
        let compiler = format!("clang++-{level}");
        match Command::new(&compiler).args(["-std=c++20", "-fsyntax-only"]).arg(&path).output() {
            Ok(output) => verdicts.push((compiler, output.status.success())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => panic!("{compiler}: {e}"),
        }
    }
    let accepted = verdicts[0].1;
    assert!(verdicts.iter().all(|&(_, ok)| ok == accepted), "{verdicts:?}\n{src}");
    accepted
}

/// `src` with a proof after the declaration of `p` that it points to `ty`.
fn with_proof(src: &str, ty: &str) -> String {
    let at = src.find("*p").unwrap();
    let end = at + src[at..].find(';').unwrap() + 1;
    let proof = format!(" static_assert(__is_same(decltype(p), {ty} *));");
    format!("{}{proof}{}", &src[..end], &src[end..])
}

/// Asks for every shorter spelling of each case with every tag keyword, and
/// compiles the text with that spelling. Both answers must be `valid`.
fn check(cases: &[Case], valid: bool) {
    for (tag, definition) in TAGS {
        for case in cases {
            let text = format!("namespace a {{ {definition} }}\n{}", case.text.replace('#', tag));
            let src = text.replace('@', &format!("{tag} a::S"));
            let at = src.rfind("a::S *p").unwrap() + "a::".len();
            let spellings = parse(&src, |fe, _, _| ask(fe, at, case.targets, valid, &src));
            for spelling in spellings {
                let edited = text.replace('@', &format!("{tag} {spelling}S"));
                let edited = if valid { with_proof(&edited, "::a::S") } else { edited };
                assert_eq!(compiles(&edited), valid, "{edited}");
            }
        }
    }
}

/// The spelling of each target, whose answers must be `valid`.
fn ask(fe: &FrontEnd<'_, '_>, at: usize, targets: &[&str], valid: bool, src: &str) -> Vec<String> {
    let session =
        RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
    let id = row(fe, at, RefRole::Type);
    let mut spellings = Vec::new();
    for target in targets {
        let rooted = target.starts_with("::");
        let path = target.trim_start_matches("::");
        let parts: Vec<&str> = path.split_terminator("::").collect();
        let scope = NsRef::Real(ns(fe.ast, &parts));
        let written: Vec<Symbol> = parts.iter().map(|part| fe.ast.symbols().intern(part)).collect();
        let spelling = spell(fe.ast, &written, rooted);
        let respelled = respell_admissible(&session, id, 1, scope, rooted);
        assert_eq!(respelled.is_ok(), valid, "`{spelling}S`: {respelled:?}\n{src}");
        if let Ok(proposed) = &respelled {
            assert_eq!(*proposed, written, "`{spelling}S`\n{src}");
        }
        if !written.is_empty() {
            let answer = respell_admissible_written(&session, id, 1, scope, &written, rooted);
            assert_eq!(answer.is_ok(), valid, "`{spelling}S`: {answer:?}\n{src}");
        }
        spellings.push(spelling);
    }
    spellings
}

#[test]
fn wp6279_a_type_name_in_the_way_of_a_tag_refuses_the_spelling() {
    check(SILENT, false);
    check(LOUD, false);
}

#[test]
fn wp6279_a_non_type_name_or_the_tags_own_typedef_refuses_nothing() {
    check(VALID, true);
}

#[test]
fn wp6279_a_typedef_beside_its_own_type_refuses_nothing() {
    check(ONE_TYPE, true);
}

/// A plain move of namespace `legacy` to `acme`: `struct legacy::S` finds the
/// class through a using-directive, `struct acme::S` also the typedef of
/// another nominated namespace.
#[test]
fn wp6279_a_namespace_move_beside_a_nominated_typedef_is_refused() {
    for (tag, definition) in TAGS {
        let class =
            format!("namespace legacy {{ namespace v1 {{ {definition} }} using namespace v1; }}\n");
        let user = format!("int main() {{ {tag} legacy::S *p = nullptr; return !p; }}\n");
        for (other, valid) in [
            ("", true),
            ("namespace acme { namespace { int S(int); } }\n", true),
            ("namespace acme { namespace { typedef int S; } }\n", false),
            ("namespace acme { inline namespace i { typedef int S; } }\n", false),
            ("namespace acme { namespace i { typedef int S; } using namespace i; }\n", false),
            ("namespace acme { typedef int S; }\n", false),
        ] {
            for src in [format!("{class}{other}{user}"), format!("{other}{class}{user}")] {
                parse(&src, |fe, _, _| ask_moved(fe, valid, &src));
                for spelling in ["acme", "::acme"] {
                    let edited = src
                        .replace("legacy::S", &format!("{spelling}::S"))
                        .replace("namespace legacy", "namespace acme");
                    let edited = if valid { with_proof(&edited, "::acme::v1::S") } else { edited };
                    assert_eq!(compiles(&edited), valid, "{edited}");
                }
            }
        }
    }
}

/// The same move, where `acme` nominates one namespace with the class and a
/// typedef of it, or two namespaces with one of them each.
#[test]
fn wp6279_a_namespace_move_counts_one_result_per_nominated_namespace() {
    for (tag, definition) in TAGS {
        for (other, valid) in [
            ("namespace v { inline namespace i { typedef v::S S; } }\nnamespace w {}", true),
            ("namespace w { typedef v::S S; }", false),
        ] {
            let src = format!(
                "namespace v {{ {definition} }}\n{other}\n\
                 namespace legacy {{ using namespace v; }}\n\
                 namespace acme {{ using namespace v; using namespace w; }}\n\
                 int main() {{ {tag} legacy::S *p = nullptr; return !p; }}\n"
            );
            parse(&src, |fe, _, _| ask_moved(fe, valid, &src));
            let edited = src.replace("legacy", "acme");
            let edited = if valid { with_proof(&edited, "::v::S") } else { edited };
            assert_eq!(compiles(&edited), valid, "{edited}");
        }
    }
}

/// The same count in a session that moves one of two openings of `legacy`.
#[test]
fn wp6279_a_split_session_counts_one_result_per_nominated_namespace() {
    for (tag, definition) in TAGS {
        for (other, valid) in [
            ("namespace v { inline namespace i { typedef v::S S; } }\nnamespace w {}", true),
            ("namespace w { typedef v::S S; }", false),
        ] {
            let text = format!(
                "namespace v {{ {definition} }}\n{other}\n\
                 namespace legacy {{ int j; }}\nnamespace legacy {{ int k; }}\n\
                 namespace c {{ using namespace v; using namespace w; }}\n\
                 extern {tag} v::S *p;\n"
            );
            parse(&text, |fe, _, _| {
                let moved = ns(fe.ast, &["legacy"]);
                let acme = fe.ast.symbols().intern("acme");
                let session = RequalSession::with_retained_openings(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[moved],
                    acme,
                    &[],
                )
                .unwrap();
                let id = row(fe, text.rfind("v::S *p").unwrap() + 3, RefRole::Type);
                let target = NsRef::Real(ns(fe.ast, &["c"]));
                let respelled = respell_admissible(&session, id, 1, target, false);
                assert_eq!(respelled.is_ok(), valid, "{respelled:?}\n{text}");
            });
            let edited =
                text.replace("legacy { int j", "acme { int j").replace("v::S *p", "c::S *p");
            let edited = if valid { with_proof(&edited, "::v::S") } else { edited };
            assert_eq!(compiles(&edited), valid, "{edited}");
        }
    }
}

/// `struct ::S` in a block whose using-declaration names a typedef-name for
/// `::S`: replacing no component asks for the spelling as written, with its
/// `::`, and that text compiles. The text without `::` is ill-formed.
#[test]
fn wp6279_a_rooted_tag_beside_a_using_of_its_typedef_stays_as_written() {
    for (tag, definition) in TAGS {
        for block in ["using ::S;", "using n::S; using ::S;", "using d::S;"] {
            let src = format!(
                "{definition}\nnamespace n {{ typedef ::S S; }}\nusing n::S;\n\
                 namespace d {{ using ::S; }}\n\
                 int f() {{ {block} {tag} ::S *p = nullptr; return !p; }}\n"
            );
            parse(&src, |fe, _, _| {
                let session = RequalSession::new(
                    fe.ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let id = row(fe, src.rfind("::S *p").unwrap() + 2, RefRole::Type);
                let whole = NsRef::Real(fe.ast.tu);
                for rooted in [false, true] {
                    let respelled = respell_admissible(&session, id, 0, whole, rooted);
                    assert_eq!(respelled, Ok(Vec::new()), "rooted {rooted}\n{src}");
                }
            });
            assert!(compiles(&with_proof(&src, "::S")), "{src}");
            let unrooted = src.replace("::S *p", "S *p");
            assert!(!compiles(&unrooted), "{unrooted}");
        }
    }
}

/// The witness for a kept `struct n::S`: what the edited name finds, a
/// typedef-name instead of the class or beside it.
#[test]
fn wp6279_a_kept_tag_names_the_typedef_in_the_way() {
    let src = "namespace a { struct S {}; }\nnamespace m { typedef int S; }\n\
               namespace n { using namespace a; }\nnamespace x {}\n\
               namespace n { using namespace x; }\nstruct n::S *p;\n";
    parse(src, |fe, _, _| {
        let of = |scope: &str| KeptLookupCandidate::Decl(lookup(fe.ast, ns(fe.ast, &[scope]), "S"));
        let id = row(fe, src.find("n::S *p").unwrap() + 3, RefRole::Type);
        for (to, witness) in [
            (
                "n",
                KeptQualifiedRefWitness::ReboundTerminal {
                    namespace: NsRef::Real(ns(fe.ast, &["n"])),
                    found: vec![of("m")],
                },
            ),
            (
                "x",
                KeptQualifiedRefWitness::AmbiguousTerminal { candidates: vec![of("a"), of("m")] },
            ),
        ] {
            let path = [fe.ast.symbols().intern(to)];
            let rename = [(ns(fe.ast, &["m"]), &path[..])];
            let cf = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
            let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let kept = session.check_kept_qualified_refs_in_file(fe.main_file.unwrap());
            let check = kept.iter().find(|check| check.row == id).expect("the kept name");
            let refused = check.verdict.as_ref().expect_err("the typedef is in the way");
            assert_eq!(refused.witness, Some(witness), "m -> {to}");
        }
    });
}

/// The failed `struct T::S` of an instantiation has its row.
#[test]
fn wp6279_a_failed_dependent_tag_keeps_its_specialization_row() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "test.cpp",
        "struct A { struct S {}; };\nstruct H : A { typedef int S; };\n\
         template <class T> struct Q { struct T::S *n; };\nQ<H> q;\n",
    );
    for level in LEVELS {
        let output = Command::new(env!("CARGO_BIN_EXE_kiln"))
            .args(["--driver-mode=g++", "-std=c++20", "-fsyntax-only"])
            .args(["-fkiln-written-refs", "-fkiln-dump-written-refs"])
            .arg(format!("-fclang-compat={level}"))
            .arg(&path)
            .output()
            .unwrap();
        let errors = String::from_utf8_lossy(&output.stderr);
        assert_eq!(errors.matches("error:").count(), 1, "{errors}");
        let dump = String::from_utf8_lossy(&output.stdout);
        assert!(dump.contains("'S' -> (unresolved) spec=Q<H>"), "{dump}");
    }
}

/// Asks for `acme::S` and `::acme::S` in place of `legacy::S`.
fn ask_moved(fe: &FrontEnd<'_, '_>, valid: bool, src: &str) {
    let legacy = ns(fe.ast, &["legacy"]);
    let acme = [fe.ast.symbols().intern("acme")];
    let rename = [(legacy, &acme[..])];
    let cf = NsCounterfactual { rename_ns: &rename, ..NsCounterfactual::NONE };
    let session = RequalSession::new(fe.ast, fe.sm, fe.pp.record().unwrap(), &cf);
    let at = src.find("legacy::S").unwrap() + "legacy::".len();
    let id = row(fe, at, RefRole::Type);
    for rooted in [false, true] {
        let target = NsRef::Real(legacy);
        let respelled = respell_admissible(&session, id, 1, target, rooted);
        let written = respell_admissible_written(&session, id, 1, target, &acme, rooted);
        assert_eq!(respelled.is_ok(), valid, "{respelled:?} rooted {rooted}\n{src}");
        assert_eq!(written.is_ok(), valid, "{written:?} rooted {rooted}\n{src}");
    }
}
