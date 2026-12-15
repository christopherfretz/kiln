//! Apply certified edits before checking the resulting declarations with Clang.

use super::*;
use std::fmt::Write;
use std::ops::Range;
use std::process::Command;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

#[path = "namespace_declarators.rs"]
mod namespace_declarators;

fn clang_compile_and_check(
    scratch: &Scratch,
    label: &str,
    source: &str,
    compat: u8,
    expected_error: Option<&str>,
) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let executable = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(path)
        .arg("-o")
        .arg(&executable)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {compiler} check for {label}: {e}");
            return;
        }
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    if let Some(expected) = expected_error {
        assert!(
            !output.status.success() && diagnostics.contains(expected),
            "{compiler} {label}: expected {expected:?}, got {diagnostics}\n{source}",
        );
        return;
    }
    assert!(output.status.success(), "{compiler} {label}: {diagnostics}\n{source}");
    let result = Command::new(executable).status().unwrap();
    assert!(result.success(), "{compiler} {label}: wrong member or result: {result}\n{source}");
}

fn offsets(fe: &FrontEnd<'_, '_>, span: kiln_source::Span) -> Range<usize> {
    let offset = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    offset(span.lo)..offset(span.hi)
}

/// Keep all source text outside the reported id and return-type edits.
fn spelling_edits(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    edit: &kiln_driver::MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    written_id: &str,
) -> Vec<(Range<usize>, String)> {
    spelling_edits_after(fe, src, edit, form, written_id, 0)
}

fn spelling_edits_after(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    edit: &kiln_driver::MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    written_id: &str,
    skip: usize,
) -> Vec<(Range<usize>, String)> {
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&src[id.clone()], written_id);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != Unrooted);
    let mut qualified = format!("{prefix}{}", &written_id[skip..]);
    if form == ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id, qualified)];
    if let Some((return_type, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let returning = offsets(fe, return_type);
        let insert = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        edits.push((insert..insert, format!(" -> {}", &src[returning.clone()])));
        edits.push((returning, "auto".to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }
    edits
}

fn apply_edits(src: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_unstable_by_key(|(span, _)| std::cmp::Reverse(span.start));
    let mut rewritten = src.to_owned();
    let mut previous = src.len();
    for (span, replacement) in edits {
        assert!(span.end <= previous);
        previous = span.start;
        rewritten.replace_range(span, &replacement);
    }
    rewritten
}

fn with_moved_class<T>(
    fe: &FrontEnd<'_, '_>,
    src: &str,
    keep_forward: bool,
    check: impl FnOnce(&RequalSession<'_, '_>, NsRef) -> T,
) -> T {
    let ast = fe.ast;
    let legacy = ns(ast, &["legacy"]);
    let class = lookup(ast, legacy, "X");
    let moved = if keep_forward { ast.definition(class).unwrap() } else { class };
    let opening = src.find("namespace mason { }").unwrap();
    let destination = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(opening).unwrap());
    let target =
        NsRef::Real(ast.namespace_defs().find(|n| n.namespace_kw == destination).unwrap().decl);
    let cf = NsCounterfactual {
        remove: &[(NsRef::Real(legacy), moved)],
        add: &[(target, moved)],
        ..NsCounterfactual::NONE
    };
    let paste = opening + "namespace mason { ".len();
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste).unwrap());
    let placements = [(moved, loc)];
    let session =
        RequalSession::with_placements(ast, fe.sm, fe.pp.record().unwrap(), &cf, &placements)
            .unwrap();
    check(&session, target)
}

fn move_class_text(src: &str, class: &str) -> String {
    src.replacen(class, "", 1)
        .replace("namespace mason { }", &format!("namespace mason {{\n{class}\n}}"))
}

const CLASS: &str = "struct X {
    int n;
    X(int);
    ~X();
    static int *pointer();
    static int &reference();
    static int (*function_pointer())(int);
    static int (&array_reference())[2];
    static int parenthesized();
    static StringRef data;
    int operator()(int) const;
    operator int() const;
    template<class T> static int get(T);
};";

const MEMBER_DEFINITIONS: &str = "
X::X(int value) : n(value) {}
X::~X() { ++destructions; }
int *X::pointer() { return values; }
int &X::reference() { return values[0]; }
int (*X::function_pointer())(int) { return twice; }
int (&X::array_reference())[2] { return values; }
int (X::parenthesized)() { return 29; }
StringRef X::data = 31;
int X::operator()(int value) const { return n + value; }
X::operator int() const { return n + 12; }
template<> int X::get<int>(int value) { return value + 2; }
";

const MEMBER_ROWS: [(&str, &str, RefRole); 11] = [
    ("X::X", "X", RefRole::Redecl),
    ("X::~X", "X", RefRole::Redecl),
    ("X::pointer", "pointer", RefRole::Redecl),
    ("X::reference", "reference", RefRole::Redecl),
    ("X::function_pointer", "function_pointer", RefRole::Redecl),
    ("X::array_reference", "array_reference", RefRole::Redecl),
    ("X::parenthesized", "parenthesized", RefRole::Redecl),
    ("X::data", "data", RefRole::Redecl),
    ("X::operator()", "operator()", RefRole::Redecl),
    ("X::operator int", "operator int", RefRole::Redecl),
    ("X::get<int>", "get<int>", RefRole::SpecTarget),
];

const USE_MEMBERS: &str = "
int main() {
    using OWNER::X;
    {
        X x(7);
        if (x.n != 7 || x(5) != 12 || static_cast<int>(x) != 19)
            return 1;
    }
    return !(destructions == 1 && *X::pointer() == 7 && &X::reference() == values
        && X::function_pointer()(7) == 14 && X::array_reference()[1] == 8
        && X::parenthesized() == 29 && X::data == 31 && X::get(7) == 9);
}
";

#[test]
fn moved_member_declarator_edits_compile_and_keep_their_members() {
    let src = format!(
        "using StringRef = int;\n\
         int values[] = {{7, 8}}; int destructions = 0;\n\
         int twice(int n) {{ return n * 2; }}\n\
         namespace legacy {{\n{CLASS}\n}}\n\
         namespace mason {{ }}\n\
         using namespace legacy;\n{MEMBER_DEFINITIONS}"
    );
    let scratch = Scratch::new();
    let path = scratch.write("member-forms.cpp", &src);
    for compat in [19, 22] {
        let (unrooted, rooted_data) = parse_at_compat(&path, &src, compat, |fe, _, _| {
            with_moved_class(fe, &src, false, |session, target| {
                let mut unrooted = Vec::new();
                let mut rooted_data = Vec::new();
                for (declarator, name, role) in MEMBER_ROWS {
                    let at = src.find(declarator).unwrap() + declarator.len() - name.len();
                    let id = row(fe, at, role);
                    let get = |form| {
                        respell_member_declarator_admissible(session, id, 0, target, form)
                            .unwrap_or_else(|reason| {
                                panic!("c{compat} {declarator} {form:?}: {reason:?}")
                            })
                    };
                    let edit = spelling_edits(fe, &src, &get(Unrooted), Unrooted, declarator);
                    if declarator == "X::data" {
                        assert_eq!(
                            respell_admissible(session, id, 0, target, true),
                            Err(RequalReason::QualifierGlues),
                        );
                        let rooted = get(ParenthesizedRooted);
                        rooted_data.extend(spelling_edits(
                            fe,
                            &src,
                            &rooted,
                            ParenthesizedRooted,
                            declarator,
                        ));
                        assert_eq!(
                            respell_member_declarator_admissible(
                                session,
                                id,
                                0,
                                target,
                                TrailingReturn
                            ),
                            Err(RequalReason::TrailingReturnForm),
                        );
                    } else {
                        if matches!(
                            declarator,
                            "X::X" | "X::function_pointer" | "X::array_reference"
                        ) {
                            assert_eq!(
                                respell_member_declarator_admissible(
                                    session,
                                    id,
                                    0,
                                    target,
                                    ParenthesizedRooted
                                ),
                                Err(RequalReason::UnsupportedForm),
                                "c{compat} {declarator}",
                            );
                        }
                        rooted_data.extend(edit.iter().cloned());
                    }
                    unrooted.extend(edit);
                }
                (apply_edits(&src, unrooted), apply_edits(&src, rooted_data))
            })
        });
        let use_original = USE_MEMBERS.replace("OWNER", "legacy");
        clang_compile_and_check(
            &scratch,
            "original",
            &format!("{src}{use_original}"),
            compat,
            None,
        );
        for (label, rewritten) in [("unrooted", unrooted), ("rooted-data", rooted_data)] {
            let rewritten = move_class_text(&rewritten, CLASS);
            let use_moved = USE_MEMBERS.replace("OWNER", "mason");
            clang_compile_and_check(
                &scratch,
                label,
                &format!("{rewritten}{use_moved}"),
                compat,
                None,
            );
        }
    }
}

const SPECIALIZED_CLASS: &str = "template<class T> struct X { static int get(); static int h(); template<class U> static int choose(U); };";

#[test]
fn a_moved_class_template_can_requalify_each_member_independently() {
    let members = [
        ("X<T>::h", "h", "() { return 11; }", "template<class T>", RefRole::Redecl),
        ("X<int>::get", "get", "() { return 37; }", "template<>", RefRole::Redecl),
        ("X<char>::get", "get", "() { return 41; }", "template<>", RefRole::Redecl),
        (
            "X<int>::choose<long>",
            "choose<long>",
            "(long) { return 43; }",
            "template<> template<>",
            RefRole::SpecTarget,
        ),
    ];
    let expected = [
        "mason::X<int>::h() == 11",
        "mason::X<int>::get() == 37",
        "mason::X<char>::get() == 41",
        "mason::X<int>::choose(0L) == 43",
    ];
    let scratch = Scratch::new();
    for count in 2..=members.len() {
        let mut src = format!(
            "using Result = int;\nnamespace legacy {{ {SPECIALIZED_CLASS} }}\n\
             namespace mason {{ }}\nusing namespace legacy;\n"
        );
        for (id, _, suffix, head, _) in &members[..count] {
            writeln!(src, "{head} Result {id}{suffix}").unwrap();
        }
        let path = scratch.write("specialized-members.cpp", &src);
        for compat in [19, 22] {
            let rewrites = parse_at_compat(&path, &src, compat, |fe, _, _| {
                with_moved_class(fe, &src, false, |session, target| {
                    [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                        let mut edits = Vec::new();
                        for (written, name, _, _, role) in &members[..count] {
                            let at = src.find(written).unwrap() + written.len() - name.len();
                            let id = row(fe, at, *role);
                            let ordinary = respell_admissible(session, id, 0, target, false)
                                .unwrap_or_else(|reason| panic!("c{compat} {written}: {reason:?}"));
                            assert_eq!(spell(fe.ast, &ordinary, false), "mason::");
                            let edit =
                                respell_member_declarator_admissible(session, id, 0, target, form)
                                    .unwrap_or_else(|reason| {
                                        panic!("c{compat} {written} {form:?}: {reason:?}")
                                    });
                            edits.extend(spelling_edits(fe, &src, &edit, form, written));
                        }
                        (form, move_class_text(&apply_edits(&src, edits), SPECIALIZED_CLASS))
                    })
                })
            });
            for (form, rewritten) in rewrites {
                let checks = expected[..count].join(" && ");
                let program = format!(
                    "{rewritten}\n\
                     namespace legacy {{ template<class> struct X {{\
                         static int h() {{ return -11; }} static int get() {{ return -37; }}\
                         template<class U> static int choose(U) {{ return -43; }} }}; }}\n\
                     int main() {{ return !({checks} && legacy::X<int>::h() == -11\
                         && legacy::X<int>::get() == -37 && legacy::X<int>::choose(0L) == -43); }}"
                );
                clang_compile_and_check(
                    &scratch,
                    &format!("specialized-{count}-{form:?}"),
                    &program,
                    compat,
                    None,
                );
            }
        }
    }
}

#[test]
fn moved_declarators_report_why_their_class_qualifiers_cannot_be_rewritten() {
    let cases = [
        (
            "friend",
            "",
            "",
            "struct Inspector { friend int X::get(); };\nint X::get() { return 7; }",
            "X::get",
            RefRole::Elaborated,
            false,
        ),
        (
            "macro",
            "",
            "#define OWNER X\n",
            "int OWNER::get() { return 7; }",
            "OWNER::get",
            RefRole::Redecl,
            false,
        ),
        (
            "ambiguous",
            "inline namespace side { namespace mason { struct X { static int get() { return -7; } }; } }\n",
            "",
            "int X::get() { return 7; }",
            "X::get",
            RefRole::Redecl,
            false,
        ),
        ("forward", "", "", "int X::get() { return 7; }", "X::get", RefRole::Redecl, true),
    ];
    for (label, prefix, directive, declaration, declarator, role, keep_forward) in cases {
        let forward = if keep_forward { "struct X; " } else { "" };
        let src = format!(
            "namespace legacy {{ {forward}struct X {{ static int get(); }}; }}\n\
             namespace mason {{ }}\n\
             {prefix}using namespace legacy;\n{directive}{declaration}\n\
             int main() {{ return legacy::X::get() != 7; }}\n"
        );
        let scratch = Scratch::new();
        let path = scratch.write("decl.cpp", &src);
        for compat in [19, 22] {
            parse_at_compat(&path, &src, compat, |fe, _, _| {
                with_moved_class(fe, &src, keep_forward, |session, target| {
                    let at = src.find(declarator).unwrap() + declarator.len() - "get".len();
                    let id = row(fe, at, role);
                    let reason = match label {
                        "friend" => RequalReason::FriendMemberDeclarator,
                        "macro" => RequalReason::QualifierIsMacro(fe.ast.symbols().intern("OWNER")),
                        "ambiguous" => RequalReason::QualifierUnstable,
                        "forward" => RequalReason::KeptClassRedeclaration,
                        _ => unreachable!(),
                    };
                    assert_eq!(
                        respell_admissible(session, id, 0, target, false),
                        Err(reason.clone()),
                        "c{compat} {label}: ordinary respelling",
                    );
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert_eq!(
                            respell_member_declarator_admissible(session, id, 0, target, form),
                            Err(reason.clone()),
                            "c{compat} {label} {form:?}",
                        );
                    }
                });
            });
            clang_compile_and_check(&scratch, label, &src, compat, None);
            if label == "ambiguous" {
                let proposed = move_class_text(&src, "struct X { static int get(); };")
                    .replace("int X::get()", "int (::mason::X::get)()")
                    .replace("return legacy::X::get() != 7;", "return 0;");
                clang_compile_and_check(
                    &scratch,
                    "ambiguous-rooted",
                    &proposed,
                    compat,
                    Some("reference to 'mason' is ambiguous"),
                );
            }
        }
    }
}

#[test]
fn kept_explicit_member_instantiation_blocks_independent_declarator_edits() {
    let src = "namespace legacy { template<class T> struct X { static int get(); static int h(); }; }\n\
               namespace mason { }\n\
               using namespace legacy;\n\
               template<class T> int X<T>::get() { return 37; }\n\
               template<class T> int X<T>::h() { return 11; }\n\
               template int X<int>::get();\n";
    parse_member_declarators(src, |fe| {
        with_moved_class(fe, src, false, |session, target| {
            let id = row(fe, src.find("::h()").unwrap() + "::".len(), RefRole::Redecl);
            assert!(respell_admissible(session, id, 0, target, false).is_err());
            for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                assert!(
                    respell_member_declarator_admissible(session, id, 0, target, form).is_err(),
                    "{form:?}",
                );
            }
        });
    });
}

#[test]
fn member_conversion_to_a_named_type_reports_lookup_refusal() {
    let src = "struct Y {};\nnamespace legacy { struct X { operator Y() const; }; }\n\
               namespace mason { }\nusing namespace legacy;\nX::operator Y() const { return {}; }\n";
    parse_member_declarators(src, |fe| {
        with_moved_class(fe, src, false, |session, target| {
            let id = row(fe, src.rfind("operator Y").unwrap(), RefRole::Redecl);
            assert_eq!(
                respell_admissible(session, id, 0, target, false),
                Err(RequalReason::ConversionTypeLookup),
            );
            assert_eq!(
                respell_member_declarator_admissible(session, id, 0, target, Unrooted),
                Err(RequalReason::ConversionTypeLookup),
            );
        });
    });
}

#[test]
fn synthetic_destination_overlapping_an_inline_namespace_reports_conflict() {
    let src = "namespace legacy { struct X { static int get(); }; }\n\
               inline namespace side { namespace mason {} }\n\
               using namespace legacy;\nint X::get() { return 7; }\n";
    let scratch = Scratch::new();
    let path = scratch.write("inline-destination.cpp", src);
    for compat in [19, 22] {
        parse_at_compat(&path, src, compat, |fe, _, _| {
            let ast = fe.ast;
            let legacy = ns(ast, &["legacy"]);
            let class = lookup(ast, legacy, "X");
            let target = NsRef::New(0);
            let new_ns = [NewNs {
                parent: NsRef::Real(ast.tu),
                name: ast.symbols().intern("mason"),
                inline: false,
            }];
            let cf = NsCounterfactual {
                new_ns: &new_ns,
                remove: &[(NsRef::Real(legacy), class)],
                add: &[(target, class)],
                ..NsCounterfactual::NONE
            };
            let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &cf);
            let id = row(fe, src.rfind("::get").unwrap() + "::".len(), RefRole::Redecl);
            assert_eq!(
                respell_admissible(&session, id, 0, target, true),
                Err(RequalReason::QualifierUnstable),
            );
            for form in [ParenthesizedRooted, TrailingReturn] {
                assert_eq!(
                    respell_member_declarator_admissible(&session, id, 0, target, form),
                    Err(RequalReason::QualifierUnstable),
                );
            }
        });
        let proposed = "namespace mason { struct X { static int get(); }; }\n\
                        inline namespace side { namespace mason {} }\n\
                        int (::mason::X::get)() { return 7; }";
        clang_compile_and_check(
            &scratch,
            "inline-destination-conflict",
            proposed,
            compat,
            Some("reference to 'mason' is ambiguous"),
        );
    }
}

#[test]
fn class_member_form_replays_each_template_id_return_name_after_reentry() {
    let class = "struct X { Box<int> f(); types::Ptr<types::Tag> g() const; };";
    let source = format!(
        "template<class T> struct Box {{ int value; }};
         namespace types {{ struct Tag {{}}; template<class T> using Ptr = Box<T>; }}
         namespace legacy {{}}
         namespace legacy {{ {class} }}
         namespace mason {{ }}
         using namespace legacy;
         Box<int> X::f() {{ return {{7}}; }}
         types::Ptr<types::Tag> X::g() const {{ return {{13}}; }}\n"
    );
    let scratch = Scratch::new();
    let path = scratch.write("class-template-id.cpp", &source);
    for compat in [19, 22] {
        let applied = parse_at_compat(&path, &source, compat, |fe, _, _| {
            let ast = fe.ast;
            let class_decl = lookup(ast, ns(ast, &["legacy"]), "X");
            let selected = ast.decls.lexical_ctx(class_decl).unwrap();
            let opening = ast.namespace_def(selected).unwrap();
            let renamed = ast.symbols().intern("renamed");
            let base =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            with_moved_class(fe, &source, false, |session, target| {
                [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                    let mut moved = Vec::new();
                    let mut in_place =
                        vec![(offsets(fe, opening.name.unwrap()), "renamed".to_owned())];
                    for written in ["X::f", "X::g"] {
                        let id = row(fe, source.find(written).unwrap() + 3, RefRole::Redecl);
                        let edit =
                            respell_member_declarator_admissible(session, id, 0, target, form)
                                .unwrap();
                        moved.extend(spelling_edits(fe, &source, &edit, form, written));
                        let edit = kiln_driver::respell_member_declarator_in_place(
                            &base,
                            id,
                            &[selected],
                            renamed,
                            form,
                        )
                        .unwrap();
                        in_place.extend(spelling_edits(
                            fe,
                            &source,
                            &edit.declarator,
                            form,
                            written,
                        ));
                    }
                    (
                        move_class_text(&apply_edits(&source, moved), class),
                        apply_edits(&source, in_place),
                    )
                })
            })
        });
        for (index, (moved, in_place)) in applied.iter().enumerate() {
            for (dest, edited) in [("mason", moved), ("renamed", in_place)] {
                let program = format!(
                    "{edited}int main() {{ {dest}::X x; return !(x.f().value == 7 && x.g().value == 13); }}\n"
                );
                clang_compile_and_check(
                    &scratch,
                    &format!("class-{index}-{dest}"),
                    &program,
                    compat,
                    None,
                );
            }
        }
    }
}
