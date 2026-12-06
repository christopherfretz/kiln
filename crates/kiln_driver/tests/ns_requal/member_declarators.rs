//! Apply certified edits before checking the resulting declarations with Clang.

use super::*;
use std::ops::Range;
use std::process::Command;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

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
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&src[id.clone()], written_id);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != Unrooted);
    let mut qualified = format!("{prefix}{written_id}");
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
                let decls = [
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
                let mut unrooted = Vec::new();
                let mut rooted_data = Vec::new();
                for (declarator, name, role) in decls {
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

#[test]
fn a_moved_class_templates_explicit_member_specialization_keeps_its_definition() {
    let class = "template<class T> struct X { static int get(); };";
    let src = format!(
        "using Result = int;\n\
         namespace legacy {{ {class} }}\n\
         namespace mason {{ }}\n\
         using namespace legacy;\n\
         template<> Result X<int>::get() {{ return 37; }}\n"
    );
    let scratch = Scratch::new();
    let path = scratch.write("explicit-member.cpp", &src);
    for compat in [19, 22] {
        let rewrites = parse_at_compat(&path, &src, compat, |fe, _, _| {
            with_moved_class(fe, &src, false, |session, target| {
                let id = row(fe, src.find("::get()").unwrap() + "::".len(), RefRole::Redecl);
                let ordinary = respell_admissible(session, id, 0, target, false).unwrap();
                assert_eq!(spell(fe.ast, &ordinary, false), "mason::");
                [Unrooted, ParenthesizedRooted, TrailingReturn].map(|form| {
                    let edit = respell_member_declarator_admissible(session, id, 0, target, form)
                        .unwrap_or_else(|reason| panic!("c{compat} {form:?}: {reason:?}"));
                    let edits = spelling_edits(fe, &src, &edit, form, "X<int>::get");
                    let rewritten = apply_edits(&src, edits);
                    (form, move_class_text(&rewritten, class))
                })
            })
        });
        for (form, rewritten) in rewrites {
            let program = format!(
                "{rewritten}\n\
                 namespace legacy {{ template<class> struct X {{ static int get() {{ return -37; }} }}; }}\n\
                 int main() {{ return !(mason::X<int>::get() == 37 && legacy::X<int>::get() == -37); }}"
            );
            clang_compile_and_check(
                &scratch,
                &format!("explicit-{form:?}"),
                &program,
                compat,
                None,
            );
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
                        Err(reason),
                        "c{compat} {label}: ordinary respelling",
                    );
                    for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                        assert_eq!(
                            respell_member_declarator_admissible(session, id, 0, target, form),
                            Err(reason),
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
fn a_second_kept_explicit_member_specialization_requires_its_own_edit() {
    let src = "namespace legacy { template<class T> struct X { static int get(); }; }\n\
               namespace mason { }\n\
               using namespace legacy;\n\
               template<> int X<int>::get() { return 37; }\n\
               template<> int X<char>::get() { return 41; }\n";
    parse_member_declarators(src, |fe| {
        with_moved_class(fe, src, false, |session, target| {
            for (offset, _) in src.match_indices("::get()") {
                let id = row(fe, offset + "::".len(), RefRole::Redecl);
                assert_eq!(
                    respell_admissible(session, id, 0, target, false),
                    Err(RequalReason::MemberSpecialization),
                );
                for form in [Unrooted, ParenthesizedRooted, TrailingReturn] {
                    assert_eq!(
                        respell_member_declarator_admissible(session, id, 0, target, form),
                        Err(RequalReason::MemberSpecialization),
                        "{form:?}",
                    );
                }
            }
        });
    });
}
