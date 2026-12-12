//! Applied member-declarator edits ([namespace.memdef], [basic.lookup.qual]).

use std::ops::Range;
use std::process::Command;

use kiln_driver::{
    InPlaceMemberDeclaratorEdit, MemberDeclaratorForm, respell_member_declarator_in_place,
};
use kiln_source::Span;

use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];

fn apply(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    opening: DeclId,
    form: MemberDeclaratorForm,
    fix: InPlaceMemberDeclaratorEdit,
) -> String {
    let ast = fe.ast;
    let byte = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    let range = |span: Span| byte(span.lo)..byte(span.hi);
    let target = ast.namespace_def(opening).unwrap();
    let root = ast.namespace_def(target.first_decl).unwrap();
    let edit = fix.declarator;
    let id = range(edit.declarator_id);
    let replace = range(fix.replace_namespace);
    assert_eq!(replace.start, id.start);
    assert!(replace.end < id.end);
    assert!(source[replace.end..id.end].starts_with('X'));
    let namespace = edit
        .namespace_prefix
        .iter()
        .map(|s| s.as_str(ast.symbols()))
        .collect::<Vec<_>>()
        .join("::");
    let rooted = if form == Unrooted { "" } else { "::" };
    let mut declarator = format!("{rooted}{namespace}::{}", &source[replace.end..id.end]);
    if form == ParenthesizedRooted {
        declarator = format!("({declarator})");
    }
    let mut replacements: Vec<(Range<usize>, String)> =
        vec![(id, declarator), (range(root.name.unwrap()), "mason".to_owned())];
    if let Some((ty, insert)) = edit.trailing_return {
        assert_eq!(form, TrailingReturn);
        let ty = range(ty);
        let insert = byte(insert);
        replacements.push((insert..insert, format!(" -> {}", &source[ty.clone()])));
        replacements.push((ty, "auto".to_owned()));
    } else {
        assert_ne!(form, TrailingReturn);
    }
    replacements.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut edited = source.to_owned();
    let mut previous = source.len();
    for (range, text) in replacements {
        assert!(range.end <= previous);
        previous = range.start;
        edited.replace_range(range, &text);
    }
    edited
}

pub(super) fn clang(sources: &Sources, compat: &str, program: &str, error: Option<&str>) {
    clang_units(sources, compat, program, &[], error);
}

pub(super) fn clang_units(
    sources: &Sources,
    compat: &str,
    program: &str,
    other_units: &[&str],
    error: Option<&str>,
) {
    let path = sources.0.join("edited.cpp");
    std::fs::write(&path, program).unwrap();
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .arg("-std=c++2c")
        .arg(&path)
        .args(other_units.iter().map(|unit| sources.0.join(unit)))
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(output) => output,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping oracle {compiler}: {err}");
            return;
        }
        Err(err) => panic!("could not run {compiler}: {err}"),
    };
    let diagnostics = String::from_utf8_lossy(&output.stderr);
    if let Some(reason) = error {
        assert!(
            !output.status.success() && diagnostics.contains(reason),
            "{compiler}: {diagnostics}\n{program}"
        );
    } else {
        assert!(output.status.success(), "{compiler}: {diagnostics}\n{program}");
        let status = Command::new(exe).status().unwrap();
        assert!(status.success(), "{compiler}: wrong binding or result: {status}\n{program}");
    }
}

#[test]
fn compile_in_place_member_definitions_with_a_retained_opening() {
    let header = "namespace legacy::detail { constexpr int retained() { return 29; } }\nusing namespace legacy;";
    for (source, terminal, opener, old_prefix) in [
        (
            "#include \"lookup.h\"\n\
             using StringRef = int;\n\
             namespace legacy::detail {\n\
             #define VALUE 37\n\
             struct X { StringRef get(); }; }\n\
             StringRef detail::X::get() { return VALUE; }\n",
            "detail::X::get",
            "detail",
            "detail::",
        ),
        (
            "#include \"lookup.h\"\n\
             using StringRef = int;\n\
             namespace legacy {\n\
             #define VALUE 37\n\
             namespace detail { struct X { StringRef get(); }; }\n\
             StringRef detail::X::get() { return VALUE; } }\n",
            "detail::X::get",
            "legacy",
            "detail::",
        ),
        (
            "#include \"lookup.h\"\n\
             namespace legacy::detail {\n\
             using StringRef = int;\n\
             struct X { StringRef get(); };\n\
             StringRef X::get() { return 37; } }\n",
            "X::get",
            "detail",
            "",
        ),
    ] {
        let sources = Sources::new(header, source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session =
                    RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
                let terminal = row(fe, source, terminal);
                let opening = opening(fe, "main.cpp", opener);
                let root = ast.symbols().intern("mason");
                for form in FORMS {
                    let fix = respell_member_declarator_in_place(&session, terminal, &[opening], root, form)
                        .unwrap_or_else(|reason| panic!("c{compat} {form:?}: {reason:?}"));
                    assert_eq!(fix.declarator.namespace_prefix, [root, ast.symbols().intern("detail")]);
                    assert_eq!(&source[fe.sm.offset_of(fix.replace_namespace.lo).unwrap().1 as usize
                        ..fe.sm.offset_of(fix.replace_namespace.hi).unwrap().1 as usize], old_prefix);
                    let edited = apply(fe, source, opening, form, fix);
                    let program = format!(
                        "{edited}\n\
                         namespace legacy::detail {{ struct X {{ int get() {{ return -37; }} }}; }}\n\
                         int main() {{ return !(mason::detail::X{{}}.get() == 37\n\
                             && legacy::detail::X{{}}.get() == -37 && legacy::detail::retained() == 29); }}"
                    );
                    clang(&sources, compat, &program, None);
                }
            });
        }
    }
}

#[test]
fn check_in_place_member_return_lookup_under_the_opening_partition() {
    for (kept, selected, trailing) in
        [("using Result = long;", "", true), ("", "using Result = long;", false)]
    {
        let header = format!("namespace legacy {{ {kept} }}");
        let source = format!(
            "#include \"lookup.h\"\n\
             using Result = int;\n\
             namespace legacy {{ {selected} struct X {{ ::Result get(); }}; }}\n\
             Result legacy::X::get() {{ return 7; }}\n"
        );
        let sources = Sources::new(&header, &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let terminal = row(fe, &source, "X::get");
                let opening = opening(fe, "main.cpp", "legacy");
                for form in FORMS {
                    let fix = respell_member_declarator_in_place(
                        &session,
                        terminal,
                        &[opening],
                        ast.symbols().intern("mason"),
                        form,
                    );
                    if form == TrailingReturn && !trailing {
                        assert_eq!(fix, Err(RequalReason::TrailingReturnLookup));
                    } else {
                        let edited = apply(fe, &source, opening, form, fix.unwrap());
                        clang(
                            &sources,
                            compat,
                            &format!("{edited}\nint main() {{ return mason::X{{}}.get() != 7; }}"),
                            None,
                        );
                    }
                }
            });
        }
    }
}

#[test]
fn check_in_place_member_specializations_and_kept_instantiations() {
    for extra in ["", "extern template struct legacy::X<long>;"] {
        let source = format!(
            "using StringRef = int;\n\
             namespace legacy {{ template<class T> struct X {{ static StringRef get(); }}; }}\n\
             template<> StringRef legacy::X<int>::get() {{ return 43; }}\n{extra}\n"
        );
        let sources = Sources::new("", &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
                let terminal = row(fe, &source, "X<int>::get");
                let opening = opening(fe, "main.cpp", "legacy");
                for form in FORMS {
                    let fix = respell_member_declarator_in_place(
                        &session, terminal, &[opening], ast.symbols().intern("mason"), form,
                    );
                    if extra.is_empty() {
                        let edited = apply(fe, &source, opening, form, fix.unwrap());
                        let program = format!(
                            "{edited}\n\
                             namespace legacy {{ template<class> struct X {{ static int get() {{ return -43; }} }}; }}\n\
                             int main() {{ return !(mason::X<int>::get() == 43 && legacy::X<int>::get() == -43); }}"
                        );
                        clang(&sources, compat, &program, None);
                    } else {
                        assert_eq!(fix, Err(RequalReason::MemberSpecialization));
                    }
                }
            });
        }
    }
}

#[test]
fn in_place_member_refuses_a_definition_in_a_retained_opening() {
    let source = "namespace legacy { struct X { int get(); }; }\n\
                  namespace legacy { int X::get() { return 7; } }\n";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, source, "X::get");
            let selected = opening(fe, "main.cpp", "legacy");
            for form in FORMS {
                assert_eq!(
                    respell_member_declarator_in_place(
                        &session,
                        id,
                        &[selected],
                        ast.symbols().intern("mason"),
                        form,
                    ),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} {form:?}",
                );
            }
        });
        let proposed = source
            .replacen("namespace legacy", "namespace mason", 1)
            .replace("int X::get", "int mason::X::get");
        clang(
            &sources,
            compat,
            &format!("{proposed}\nint main() {{ return 0; }}"),
            Some("does not enclose"),
        );
    }
}

#[test]
fn rooted_in_place_member_forms_escape_a_using_directive_shadow() {
    let source = "using StringRef = int;\n\
                  namespace legacy { struct X { StringRef get(); }; }\n\
                  namespace wrong { namespace mason { struct X { int get() { return -7; } }; } }\n\
                  using namespace wrong;\n\
                  StringRef legacy::X::get() { return 7; }\n";
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let id = row(fe, source, "X::get");
            let selected = opening(fe, "main.cpp", "legacy");
            for form in FORMS {
                let fix = respell_member_declarator_in_place(
                    &session,
                    id,
                    &[selected],
                    ast.symbols().intern("mason"),
                    form,
                );
                if form == Unrooted {
                    assert_eq!(fix, Err(RequalReason::QualifierUnstable));
                } else {
                    let edited = apply(fe, source, selected, form, fix.unwrap());
                    let program = format!(
                        "{edited}\nint main() {{ return !(::mason::X{{}}.get() == 7\n\
                         && wrong::mason::X{{}}.get() == -7); }}"
                    );
                    clang(&sources, compat, &program, None);
                }
            }
        });
    }
}

#[test]
fn in_place_member_retains_named_refusals() {
    for (header, selected, definition, qualifier, role, reason) in [
        (
            "",
            "",
            "#define CLASS legacy::X\nint CLASS::get() { return 7; }",
            "CLASS::get",
            RefRole::Redecl,
            "qualifier-macro",
        ),
        (
            "",
            "#define mason poison\n",
            "#undef mason\nint legacy::X::get() { return 7; }",
            "legacy::X::get",
            RefRole::Redecl,
            "opener-macro",
        ),
        (
            "",
            "",
            "#define mason poison\nint legacy::X::get() { return 7; }",
            "legacy::X::get",
            RefRole::Redecl,
            "use-macro",
        ),
        (
            "",
            "",
            "struct Inspector { friend int legacy::X::get(); };",
            "legacy::X::get",
            RefRole::Elaborated,
            "friend",
        ),
        (
            "namespace legacy { struct X; }\n",
            "",
            "int legacy::X::get() { return 7; }",
            "legacy::X::get",
            RefRole::Redecl,
            "forward",
        ),
        (
            "",
            "",
            "namespace legacy { struct X; }\nint legacy::X::get() { return 7; }",
            "legacy::X::get",
            RefRole::Redecl,
            "forward",
        ),
        (
            "",
            "",
            "inline namespace Other { namespace mason {} }\nint legacy::X::get() { return 7; }",
            "legacy::X::get",
            RefRole::Redecl,
            "inline",
        ),
    ] {
        let source = format!(
            "#include \"lookup.h\"\n{selected}namespace legacy {{ struct X {{ int get(); }}; }}\n{definition}\n"
        );
        let sources = Sources::new(header, &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session = RequalSession::new(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &NsCounterfactual::NONE,
                );
                let offset = source.find(qualifier).unwrap() + qualifier.len() - "get".len();
                let at = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
                let (id, _) = ast
                    .written_refs
                    .iter()
                    .find(|(_, row)| row.range.lo == at && row.role == role)
                    .unwrap();
                let selected = opening(fe, "main.cpp", "legacy");
                let root = ast.symbols().intern("mason");
                let refusal = match reason {
                    "qualifier-macro" => {
                        RequalReason::QualifierIsMacro(ast.symbols().intern("CLASS"))
                    }
                    "opener-macro" | "use-macro" => RequalReason::QualifierIsMacro(root),
                    "friend" => RequalReason::FriendMemberDeclarator,
                    "forward" => RequalReason::KeptClassRedeclaration,
                    "inline" => RequalReason::QualifierUnstable,
                    _ => unreachable!(),
                };
                for form in FORMS {
                    assert_eq!(
                        respell_member_declarator_in_place(&session, id, &[selected], root, form,),
                        Err(refusal),
                        "c{compat} {reason} {form:?}",
                    );
                }
            });
        }
    }
}

#[test]
fn compile_flat_in_place_member_functions_and_static_data() {
    let header = "namespace legacy { constexpr int retained = 29; }";
    for (member, definition, spelling, expression, static_data) in [
        (
            "StringRef get();",
            "StringRef X::get() { return 7; }",
            "X::get",
            "mason::X{}.get()",
            false,
        ),
        ("static StringRef data;", "StringRef X::data = 7;", "X::data", "mason::X::data", true),
    ] {
        let source = format!(
            "#include \"lookup.h\"\n\
             using StringRef = int;\n\
             namespace legacy {{ struct X {{ {member} }}; }}\n\
             using namespace legacy;\n\
             {definition}\n"
        );
        let sources = Sources::new(header, &source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let session =
                    RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
                let terminal = row(fe, &source, spelling);
                let opening = opening(fe, "main.cpp", "legacy");
                let root = ast.symbols().intern("mason");
                for form in FORMS {
                    let fix = respell_member_declarator_in_place(
                        &session, terminal, &[opening], root, form,
                    );
                    if form == TrailingReturn && static_data {
                        assert_eq!(fix, Err(RequalReason::TrailingReturnForm));
                        continue;
                    }
                    let fix = fix.unwrap_or_else(|reason| panic!("c{compat} {spelling} {form:?}: {reason:?}"));
                    assert_eq!(fix.declarator.namespace_prefix, [root]);
                    assert_eq!(fix.replace_namespace.lo, fix.replace_namespace.hi);
                    let edited = apply(fe, &source, opening, form, fix);
                    let program = format!(
                        "{edited}\nint main() {{ return !({expression} == 7 && legacy::retained == 29); }}"
                    );
                    clang(&sources, compat, &program, None);
                    if form == Unrooted {
                        let plain_rooted = program.replace("StringRef mason::", "StringRef ::mason::");
                        clang(&sources, compat, &plain_rooted, Some("is not a class, namespace, or enumeration"));
                    }
                }
            });
        }
    }
}
