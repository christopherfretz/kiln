//! Freshness of the destination root namespace across in-place declarator and
//! split requalification queries (`[basic.link]`, `[dcl.meaning.general]/3.5`,
//! `[namespace.def]`, `[namespace.memdef]/3`, `[temp.friend]/1`).
//!
//! Block-scope `extern` variable and function declarations target their
//! innermost enclosing namespace scope even though they are absent from the
//! namespace's ordinary lookup table. Hidden friend declarations and dependent
//! friend class templates likewise reserve their name in the enclosing
//! namespace. Introducing a destination root namespace with the same name must
//! refuse with `RequalReason::QualifierUnstable`, while non-colliding local
//! declarations and declarations in unrelated namespaces continue to certify.

use std::ops::Range;

use kiln_driver::{
    InPlaceMemberDeclaratorEdit, MemberDeclaratorForm, OpeningWrapSegment, RequalReason,
    RequalSession, SplitSide, respell_member_declarator_in_place,
    respell_namespace_declarator_in_place, respell_out_of_line_in_place,
};
use kiln_source::Span;

use super::member::clang;
use super::*;

use MemberDeclaratorForm::{ParenthesizedRooted, TrailingReturn, Unrooted};

const FORMS: [MemberDeclaratorForm; 3] = [Unrooted, ParenthesizedRooted, TrailingReturn];
const REDEF_DIAG: &str = "redefinition of 'acme' as different kind of symbol";

fn redecl_row(fe: &FrontEnd<'_, '_>, source: &str, declarator: &str) -> WrittenRefId {
    let offset = source.rfind(declarator).unwrap() + declarator.rfind("::").unwrap() + 2;
    let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
    fe.ast
        .written_refs
        .iter()
        .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
        .unwrap_or_else(|| panic!("missing declarator row for {declarator}"))
}

fn apply_declarator_edit(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    chosen: DeclId,
    new_root: &str,
    form: MemberDeclaratorForm,
    fix: InPlaceMemberDeclaratorEdit,
) -> String {
    let ast = fe.ast;
    let byte = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    let range = |span: Span| byte(span.lo)..byte(span.hi);
    let target = ast.namespace_def(chosen).unwrap();
    let root = ast.namespace_def(target.first_decl).unwrap();
    let edit = fix.declarator;
    let id = range(edit.declarator_id);
    let replace = range(fix.replace_namespace);
    assert_eq!(replace.start, id.start);
    assert!(replace.end < id.end);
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
        vec![(id, declarator), (range(root.name.unwrap()), new_root.to_owned())];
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

fn ns_and_member_unit(prefix: &str, suffix: &str) -> String {
    format!(
        "{prefix}\
namespace legacy::detail {{\n\
  int compute(int x);\n\
  struct Widget {{ int value(int x); }};\n\
}}\n\
int legacy::detail::compute(int x) {{ return x + 1; }}\n\
int legacy::detail::Widget::value(int x) {{ return x + 2; }}\n\
{suffix}"
    )
}

fn assert_all_three_in_place_refuse(label: &str, source: &str, expected_clang_diag: Option<&str>) {
    let sources = Sources::new("", source);
    let naive_edited = format!(
        "{}\nint main() {{ ::acme::detail::Widget w; return ::acme::detail::compute(1) + w.value(1) - 5; }}\n",
        source
            .replacen("namespace legacy::detail", "namespace acme::detail", 1)
            .replace("legacy::detail::compute", "::acme::detail::compute")
            .replace("legacy::detail::Widget::value", "::acme::detail::Widget::value")
    );
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let chosen = opening(fe, "main.cpp", "detail");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let fn_row = redecl_row(fe, source, "legacy::detail::compute");
            let mem_row = redecl_row(fe, source, "legacy::detail::Widget::value");

            assert_eq!(
                respell_out_of_line_in_place(&session, fn_row, &[chosen], acme),
                Err(RequalReason::QualifierUnstable),
                "{label} c{compat} out_of_line"
            );
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_in_place(&session, fn_row, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} namespace_declarator {form:?}"
                );
                assert_eq!(
                    respell_member_declarator_in_place(&session, mem_row, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "{label} c{compat} member_declarator {form:?}"
                );
            }
        });
        if let Some(diag) = expected_clang_diag {
            clang(&sources, compat, &naive_edited, Some(diag));
        }
    }
}

fn assert_all_three_in_place_certify(label: &str, source: &str) {
    let sources = Sources::new("", source);
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let detail = ast.symbols().intern("detail");
            let chosen = opening(fe, "main.cpp", "detail");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);

            let fn_row = redecl_row(fe, source, "legacy::detail::compute");
            let mem_row = redecl_row(fe, source, "legacy::detail::Widget::value");

            assert_eq!(
                respell_out_of_line_in_place(&session, fn_row, &[chosen], acme),
                Ok(vec![acme, detail]),
                "{label} c{compat} out_of_line"
            );
            let out_of_line_edited = format!(
                "{}\nint main() {{ return ::acme::detail::compute(1) - 2; }}\n",
                source
                    .replacen("namespace legacy::detail", "namespace acme::detail", 1)
                    .replacen("legacy::detail::compute", "::acme::detail::compute", 1)
                    .replacen("legacy::detail::Widget::value", "::acme::detail::Widget::value", 1)
            );
            clang(&sources, compat, &out_of_line_edited, None);

            for form in FORMS {
                let ns_fix =
                    respell_namespace_declarator_in_place(&session, fn_row, &[chosen], acme, form)
                        .unwrap_or_else(|e| {
                            panic!("{label} c{compat} namespace_declarator {form:?}: {e:?}")
                        });
                let ns_edited = format!(
                    "{}\nint main() {{ return ::acme::detail::compute(1) - 2; }}\n",
                    apply_declarator_edit(fe, source, chosen, "acme", form, ns_fix).replacen(
                        "legacy::detail::Widget::value",
                        "::acme::detail::Widget::value",
                        1,
                    )
                );
                clang(&sources, compat, &ns_edited, None);

                let mem_fix =
                    respell_member_declarator_in_place(&session, mem_row, &[chosen], acme, form)
                        .unwrap_or_else(|e| {
                            panic!("{label} c{compat} member_declarator {form:?}: {e:?}")
                        });
                let mem_edited = format!(
                    "{}\nint main() {{ ::acme::detail::Widget w; return w.value(1) - 3; }}\n",
                    apply_declarator_edit(fe, source, chosen, "acme", form, mem_fix).replacen(
                        "legacy::detail::compute",
                        "::acme::detail::compute",
                        1,
                    )
                );
                clang(&sources, compat, &mem_edited, None);
            }
        });
    }
}

/// `[basic.link]`, `[dcl.meaning.general]/3.5`, `[namespace.def]`: block-scope
/// `extern int acme;` and `void acme();` target TU scope and collide with
/// renaming `legacy` to `acme` in all three in-place declarator APIs.
#[test]
fn block_scope_extern_collisions_refuse_in_all_in_place_declarator_apis() {
    let cases = [
        (
            "block_extern_var_before",
            ns_and_member_unit("inline int probe() { extern int acme; return 0; }\n", ""),
        ),
        (
            "block_extern_var_after",
            ns_and_member_unit("", "inline int probe() { extern int acme; return 0; }\n"),
        ),
        (
            "block_extern_fn_before",
            ns_and_member_unit("inline void probe() { void acme(); }\n", ""),
        ),
        ("block_extern_fn_after", ns_and_member_unit("", "inline void probe() { void acme(); }\n")),
        (
            "block_extern_in_lambda",
            ns_and_member_unit(
                "inline int probe() { return [] { extern int acme; return 0; }(); }\n",
                "",
            ),
        ),
        ("tu_scope_var_control", ns_and_member_unit("int acme = 0;\n", "")),
    ];

    for (label, source) in cases {
        assert_all_three_in_place_refuse(label, &source, Some(REDEF_DIAG));
    }

    // Block-scope `extern` inside an inline namespace at TU scope also
    // reserves `acme` in TU's inline namespace set (`[namespace.def.general]`).
    let inline_ns_source = ns_and_member_unit(
        "inline namespace v1 { inline int probe() { extern int acme; return 0; } }\n",
        "",
    );
    assert_all_three_in_place_refuse("inline_ns_block_extern", &inline_ns_source, None);
}

/// `[namespace.memdef]/3`, `[temp.friend]/1`, `[namespace.def]`: friend
/// function, friend class, and dependent friend class template declarations at
/// TU scope reserve `acme` in the enclosing namespace and must refuse in all
/// three in-place declarator APIs.
#[test]
fn tu_scope_friend_collisions_refuse_in_all_in_place_declarator_apis() {
    let cases = [
        (
            "friend_fn_before",
            ns_and_member_unit("struct Host { friend void acme(); };\n", ""),
            Some(REDEF_DIAG),
        ),
        (
            "friend_fn_after",
            ns_and_member_unit("", "struct Host { friend void acme(); };\n"),
            Some(REDEF_DIAG),
        ),
        (
            "friend_struct_before",
            ns_and_member_unit("struct Host { friend struct acme; };\n", ""),
            Some(REDEF_DIAG),
        ),
        (
            "friend_struct_after",
            ns_and_member_unit("", "struct Host { friend struct acme; };\n"),
            Some(
                "implicit declaration introduced by elaborated type conflicts with a non-class type of the same name",
            ),
        ),
        (
            "dependent_friend_class_template_after",
            ns_and_member_unit(
                "",
                "template <class T> struct Host { template <class U> friend struct acme; };\n",
            ),
            Some(REDEF_DIAG),
        ),
    ];

    for (label, source, diag) in cases {
        assert_all_three_in_place_refuse(label, &source, diag);
    }
}

/// `[basic.link]`, `[namespace.def]`: unchanged C-language-linkage definitions
/// handled by `respell_namespace_declarator_in_place` must also refuse when a
/// block-scope `extern` collides with `new_root`.
#[test]
fn c_linkage_in_place_declarator_refuses_block_scope_extern_collision() {
    let source = "\
inline int probe() { extern int acme; return 0; }
namespace legacy { extern \"C\" int c_helper(); }
extern \"C\" int c_helper() { return 7; }
";
    let sources = Sources::new("", source);
    let edited = format!(
        "{}\nint main() {{ return c_helper() - 7; }}\n",
        source.replacen("namespace legacy", "namespace acme", 1)
    );
    for compat in ["19", "22"] {
        sources.check(compat, |fe| {
            let ast = fe.ast;
            let acme = ast.symbols().intern("acme");
            let chosen = opening(fe, "main.cpp", "legacy");
            let session =
                RequalSession::new(ast, fe.sm, fe.pp.record().unwrap(), &NsCounterfactual::NONE);
            let offset = source.rfind("c_helper() {").unwrap();
            let loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(offset).unwrap());
            let row_id = ast
                .written_refs
                .iter()
                .find_map(|(id, r)| (r.role == RefRole::Redecl && r.range.lo == loc).then_some(id))
                .expect("missing c_helper Redecl row");
            for form in FORMS {
                assert_eq!(
                    respell_namespace_declarator_in_place(&session, row_id, &[chosen], acme, form),
                    Err(RequalReason::QualifierUnstable),
                    "c{compat} {form:?}"
                );
            }
        });
        clang(&sources, compat, &edited, Some(REDEF_DIAG));
    }
}

/// `[basic.link]`, `[namespace.def]`: positive controls — a local class, a
/// plain local variable, a block-scope `extern` inside an unrelated namespace,
/// and a friend inside an unrelated namespace do not declare `acme` at TU
/// scope, so all three in-place declarator APIs must certify and the edited
/// programs must compile and run on Clang 19 and 22.
#[test]
fn non_colliding_local_and_other_namespace_decls_certify_in_all_in_place_apis() {
    let cases = [
        (
            "local_class",
            ns_and_member_unit(
                "inline int probe() { struct acme { int v = 1; }; return acme{}.v; }\n",
                "",
            ),
        ),
        (
            "plain_local_var",
            ns_and_member_unit("inline int probe() { int acme = 1; return acme; }\n", ""),
        ),
        (
            "block_extern_in_other_namespace",
            ns_and_member_unit(
                "namespace other { inline int probe() { extern int acme; return 0; } }\n",
                "",
            ),
        ),
        (
            "friend_in_other_namespace",
            ns_and_member_unit("namespace other { struct Host { friend void acme(); }; }\n", ""),
        ),
    ];

    for (label, source) in cases {
        assert_all_three_in_place_certify(label, &source);
    }
}

/// `[basic.link]`, `[namespace.def]`: `RequalSession::with_split_segments`
/// shares the same root-freshness check, refusing block-scope `extern` and
/// friend collisions while certifying non-colliding controls.
#[test]
fn split_session_root_freshness_matches_in_place_declarator_freshness() {
    let refusals = [
        (
            "split_block_extern_var",
            "inline int probe() { extern int acme; return 0; }\nnamespace legacy { int f() { return 1; } }\n",
        ),
        (
            "split_block_extern_fn",
            "inline void probe() { void acme(); }\nnamespace legacy { int f() { return 1; } }\n",
        ),
        (
            "split_friend_fn",
            "struct Host { friend void acme(); };\nnamespace legacy { int f() { return 1; } }\n",
        ),
        (
            "split_dep_friend_class_template",
            "namespace legacy { int f() { return 1; } }\ntemplate <class T> struct Host { template <class U> friend struct acme; };\n",
        ),
    ];
    for (label, source) in refusals {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let root = opening(fe, "main.cpp", "legacy");
                let seg = OpeningWrapSegment {
                    opening: root,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                };
                let err = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &[seg],
                    acme,
                    &[],
                )
                .unwrap_err();
                assert_eq!(err.reason, RequalReason::QualifierUnstable, "{label} c{compat}");
            });
        }
    }

    let ok_cases = [
        (
            "split_local_class",
            "inline int probe() { struct acme {}; return 0; }\nnamespace legacy { int f() { return 1; } }\n",
        ),
        (
            "split_plain_local",
            "inline int probe() { int acme = 0; return acme; }\nnamespace legacy { int f() { return 1; } }\n",
        ),
        (
            "split_other_ns_extern",
            "namespace other { inline int probe() { extern int acme; return 0; } }\nnamespace legacy { int f() { return 1; } }\n",
        ),
    ];
    for (label, source) in ok_cases {
        let sources = Sources::new("", source);
        for compat in ["19", "22"] {
            sources.check(compat, |fe| {
                let ast = fe.ast;
                let acme = ast.symbols().intern("acme");
                let root = opening(fe, "main.cpp", "legacy");
                let seg = OpeningWrapSegment {
                    opening: root,
                    start: None,
                    end: None,
                    side: SplitSide::Moved,
                };
                let res = RequalSession::with_split_segments(
                    ast,
                    fe.sm,
                    fe.pp.record().unwrap(),
                    &[root],
                    &[seg],
                    acme,
                    &[],
                );
                assert!(res.is_ok(), "{label} c{compat}: {:?}", res.err());
            });
        }
    }
}
