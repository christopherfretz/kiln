//! WP-4770: `[dcl.fct.default]/4` enforcement for friend declarations with
//! default arguments across counterfactual harmless-friend redeclarations and
//! whole-TU addition conflict checks.

use std::ops::Range;
use std::process::Command;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_lookup::{NsCounterfactual, NsRef};
use kiln_ast::written_refs::RefRole;
use kiln_driver::front_end::FrontEnd;
use kiln_driver::{
    MemberDeclaratorForm, RequalSession, respell_admissible,
    respell_namespace_declarator_admissible,
};
use kiln_source::Span;

use super::{Scratch, lookup, ns, parse_at_compat, row, spell};

const FORMS: [MemberDeclaratorForm; 3] = [
    MemberDeclaratorForm::Unrooted,
    MemberDeclaratorForm::ParenthesizedRooted,
    MemberDeclaratorForm::TrailingReturn,
];

fn offsets(fe: &FrontEnd<'_, '_>, span: Span) -> Range<usize> {
    let off = |loc| usize::try_from(fe.sm.offset_of(loc).unwrap().1).unwrap();
    off(span.lo)..off(span.hi)
}

fn apply_edits(source: &str, mut edits: Vec<(Range<usize>, String)>) -> String {
    edits.sort_by(|a, b| b.0.start.cmp(&a.0.start).then(b.0.end.cmp(&a.0.end)));
    let mut out = source.to_owned();
    for (range, text) in edits {
        out.replace_range(range, &text);
    }
    out
}

fn clang_compile_and_run(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("{label}-{compat}.cpp"), source);
    let exe = path.with_extension("run");
    let compiler = format!("clang++-{compat}");
    let output = match Command::new(&compiler)
        .args(["-std=c++20"])
        .arg(&path)
        .arg("-o")
        .arg(&exe)
        .output()
    {
        Ok(out) => out,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipping {compiler} check for {label}: {e}");
            return;
        }
        Err(e) => panic!("{compiler} {label}: {e}"),
    };
    let diag = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{compiler} {label} failed:\n{diag}\n{source}");
    let status = Command::new(&exe).status().unwrap();
    assert!(status.success(), "{compiler} {label} returned {status}:\n{source}");
}

fn clang_must_reject(scratch: &Scratch, label: &str, source: &str, compat: u8) {
    let path = scratch.write(&format!("reject-{label}-{compat}.cpp"), source);
    let compiler = format!("clang++-{compat}");
    let output =
        match Command::new(&compiler).args(["-std=c++20", "-fsyntax-only"]).arg(&path).output() {
            Ok(out) => out,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipping {compiler} reject check for {label}: {e}");
                return;
            }
            Err(e) => panic!("{compiler} {label}: {e}"),
        };
    assert!(
        !output.status.success(),
        "{compiler} {label} unexpectedly accepted ill-formed edit:\n{source}"
    );
}

fn apply_declarator_form(
    fe: &FrontEnd<'_, '_>,
    source: &str,
    edit: &kiln_driver::MemberDeclaratorEdit,
    form: MemberDeclaratorForm,
    written_id: &str,
    skip: usize,
) -> Vec<(Range<usize>, String)> {
    let id = offsets(fe, edit.declarator_id);
    assert_eq!(&source[id.clone()], written_id);
    let prefix = spell(fe.ast, &edit.namespace_prefix, form != MemberDeclaratorForm::Unrooted);
    let mut qualified = format!("{prefix}{}", &written_id[skip..]);
    if form == MemberDeclaratorForm::ParenthesizedRooted {
        qualified = format!("({qualified})");
    }
    let mut edits = vec![(id, qualified)];
    if let Some((return_type, insert)) = edit.trailing_return {
        assert_eq!(form, MemberDeclaratorForm::TrailingReturn);
        let returning = offsets(fe, return_type);
        let insert_off = usize::try_from(fe.sm.offset_of(insert).unwrap().1).unwrap();
        edits.push((insert_off..insert_off, format!(" -> {}", &source[returning.clone()])));
        edits.push((returning, "auto".to_owned()));
    } else {
        assert_ne!(form, MemberDeclaratorForm::TrailingReturn);
    }
    edits
}

struct RefuseSpec {
    label: &'static str,
    prefix: &'static str,
    donor_decl: &'static str,
    donor_name: Option<&'static str>,
    n_body: &'static str,
    query_anchor: &'static str,
    def_line: &'static str,
}

fn assert_refused_and_clang_rejects(scratch: &Scratch, spec: &RefuseSpec) {
    for (pos_tag, n_block) in [
        ("before", format!("namespace N {{ /*P*/ {} }}", spec.n_body)),
        ("after", format!("namespace N {{ {} /*P*/ }}", spec.n_body)),
    ] {
        let source = format!(
            "{}namespace D {{ {} }}\n{n_block}\n{}\n",
            spec.prefix, spec.donor_decl, spec.def_line
        );
        let file = scratch.write(&format!("wp4770-{}-{pos_tag}.cpp", spec.label), &source);
        let edited_add = source.replace("/*P*/", spec.donor_decl);
        let edited_move = edited_add.replacen(spec.donor_decl, "", 1);
        for compat in [19, 22] {
            clang_must_reject(
                scratch,
                &format!("{}-{pos_tag}-add", spec.label),
                &edited_add,
                compat,
            );
            clang_must_reject(
                scratch,
                &format!("{}-{pos_tag}-move", spec.label),
                &edited_move,
                compat,
            );
            parse_at_compat(&file, &source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_ns = NsRef::Real(ns(ast, &["N"]));
                let d_ns = ns(ast, &["D"]);
                let added = match spec.donor_name {
                    Some(name) => lookup(ast, d_ns, name),
                    None => ast
                        .members(d_ns)
                        .find(|&d| ast.decls.get(d).kind() == DeclKind::Using)
                        .expect("using-declaration in D"),
                };
                let paste_off = source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, source.find(spec.query_anchor).unwrap() + 3, RefRole::Redecl);
                for is_move in [false, true] {
                    let remove_arr = [(NsRef::Real(d_ns), added)];
                    let cf = NsCounterfactual {
                        remove: if is_move { &remove_arr } else { &[] },
                        add: &[(n_ns, added)],
                        ..NsCounterfactual::NONE
                    };
                    let places = [(added, paste_loc)];
                    let session = RequalSession::with_placements(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &cf,
                        &places,
                    )
                    .unwrap_or_else(|r| {
                        panic!("{} {pos_tag} move={is_move}: with_placements {r:?}", spec.label)
                    });
                    assert!(
                        respell_admissible(&session, def_id, 1, n_ns, false).is_err(),
                        "{} {pos_tag} move={is_move} c{compat}: plain respell must refuse",
                        spec.label
                    );
                    for form in FORMS {
                        assert!(
                            respell_namespace_declarator_admissible(
                                &session, def_id, 1, n_ns, form
                            )
                            .is_err(),
                            "{} {pos_tag} move={is_move} c{compat} {form:?}: declarator must refuse",
                            spec.label
                        );
                    }
                }
            });
        }
    }
}

/// `[dcl.fct.default]/4` (WP-4770): a kept friend definition specifying a
/// default argument in `N` must refuse any carried friend redeclaration,
/// non-friend redeclaration, conflicting `using`-declaration, or friend
/// function-template redeclaration added to `N` (add-only and move, before
/// and after, even when querying unrelated `N::g`). Both clang 19 and 22
/// reject every edited program.
#[test]
fn wp4770_kept_friend_default_arg_additions_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    let specs = [
        RefuseSpec {
            label: "kept-friend-defarg-plus-friend",
            prefix: "",
            donor_decl: "struct S { friend void f(int); };",
            donor_name: Some("S"),
            n_body: "struct K { friend void f(int = 0) {} }; void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
        RefuseSpec {
            label: "kept-friend-defarg-plus-nonfriend",
            prefix: "",
            donor_decl: "void f(int);",
            donor_name: Some("f"),
            n_body: "struct K { friend void f(int = 0) {} }; void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
        RefuseSpec {
            label: "kept-friend-defarg-plus-using",
            prefix: "namespace other { void f(int); }\n",
            donor_decl: "using other::f;",
            donor_name: None,
            n_body: "struct K { friend void f(int = 0) {} }; void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
        RefuseSpec {
            label: "kept-friend-tmpl-defarg-plus-friend",
            prefix: "",
            donor_decl: "struct S { template<class T> friend void f(T); };",
            donor_name: Some("S"),
            n_body: "struct K { template<class T> friend void f(T = 0) {} }; void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
    ];
    for spec in &specs {
        assert_refused_and_clang_rejects(&scratch, spec);
    }
}

/// `[dcl.fct.default]/4` (WP-4770): symmetric direction — a carried friend
/// definition with a default argument added/moved into `N` beside a kept
/// non-friend declaration, kept friend declaration, or kept function template
/// refuses across plain respell and all declarator forms (before and after,
/// querying unrelated `N::g`), and clang 19/22 reject every edited program.
#[test]
fn wp4770_carried_friend_default_arg_additions_refuse_and_clang_rejects() {
    let scratch = Scratch::new();
    let specs = [
        RefuseSpec {
            label: "carried-friend-defarg-plus-kept-nonfriend",
            prefix: "",
            donor_decl: "struct S { friend void f(int = 0) {} };",
            donor_name: Some("S"),
            n_body: "void f(int); void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
        RefuseSpec {
            label: "carried-friend-defarg-plus-kept-friend",
            prefix: "",
            donor_decl: "struct S { friend void f(int = 0) {} };",
            donor_name: Some("S"),
            n_body: "struct K { friend void f(int); }; void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
        RefuseSpec {
            label: "carried-friend-tmpl-defarg-plus-kept-tmpl",
            prefix: "",
            donor_decl: "struct S { template<class T> friend void f(T = 0) {} };",
            donor_name: Some("S"),
            n_body: "template<class T> void f(T); void g();",
            query_anchor: "N::g()",
            def_line: "void N::g() {}",
        },
    ];
    for spec in &specs {
        assert_refused_and_clang_rejects(&scratch, spec);
    }
}

/// `[dcl.fct.default]/4` (WP-4770) controls: kept non-friend declarations or
/// definitions with default arguments (redeclared by a carried non-default
/// friend) and a kept friend definition with a default argument paired with a
/// distinct-signature friend overload still certify across plain respell and
/// all declarator forms, and the applied edits compile and run under clang 19
/// and 22.
#[test]
fn wp4770_non_friend_default_arg_and_distinct_overload_certify_and_run() {
    let scratch = Scratch::new();
    let cases = [
        (
            "kept-nonfriend-decl-defarg",
            "struct S { friend void f(int); };",
            "void f(int = 40); void g();",
            "void N::f(int x) { res += x; }\nvoid N::g() { N::f(); res += 2; }\n",
            "int main() { N::g(); return res != 42; }\n",
        ),
        (
            "kept-nonfriend-def-defarg",
            "struct S { friend void f(int); };",
            "void f(int x = 40) { res += x; } void g();",
            "void N::g() { N::f(); res += 2; }\n",
            "int main() { N::g(); return res != 42; }\n",
        ),
        (
            "kept-friend-defarg-distinct-sig",
            "struct S { friend void f(long); };",
            "struct K { friend void f(int x = 40) { res += x; } }; void g();",
            "void N::g() { res += 42; }\n",
            "int main() { N::g(); return res != 42; }\n",
        ),
    ];
    for (label, donor_decl, n_body, defs, main_fn) in cases {
        let source = format!(
            "int res = 0;\n\
             namespace D {{ {donor_decl} }}\n\
             namespace N {{ {n_body} /*P*/ }}\n\
             {defs}{main_fn}"
        );
        let file = scratch.write(&format!("wp4770-ok-{label}.cpp"), &source);
        for compat in [19, 22] {
            let compiled = parse_at_compat(&file, &source, compat, |fe, _, _| {
                let ast = fe.ast;
                let n_ns = NsRef::Real(ns(ast, &["N"]));
                let d_ns = ns(ast, &["D"]);
                let added = lookup(ast, d_ns, "S");
                let paste_off = source.find("/*P*/").unwrap();
                let paste_loc = fe.sm.loc(fe.main_file.unwrap(), u32::try_from(paste_off).unwrap());
                let def_id = row(fe, source.find("N::g()").unwrap() + 3, RefRole::Redecl);
                let mut outputs = Vec::new();
                for is_move in [false, true] {
                    let remove_arr = [(NsRef::Real(d_ns), added)];
                    let cf = NsCounterfactual {
                        remove: if is_move { &remove_arr } else { &[] },
                        add: &[(n_ns, added)],
                        ..NsCounterfactual::NONE
                    };
                    let places = [(added, paste_loc)];
                    let session = RequalSession::with_placements(
                        ast,
                        fe.sm,
                        fe.pp.record().unwrap(),
                        &cf,
                        &places,
                    )
                    .unwrap_or_else(|r| panic!("{label} move={is_move}: with_placements {r:?}"));
                    let plain = respell_admissible(&session, def_id, 1, n_ns, false)
                        .unwrap_or_else(|r| {
                            panic!("{label} move={is_move} c{compat}: plain {r:?}")
                        });
                    assert_eq!(spell(ast, &plain, false), "N::");
                    for form in FORMS {
                        let edit = respell_namespace_declarator_admissible(
                            &session, def_id, 1, n_ns, form,
                        )
                        .unwrap_or_else(|r| {
                            panic!("{label} move={is_move} c{compat} {form:?}: {r:?}")
                        });
                        let mut edits =
                            apply_declarator_form(fe, &source, &edit, form, "N::g", "N::".len());
                        if is_move {
                            let cut_start = source.find(donor_decl).unwrap();
                            edits.push((cut_start..cut_start + donor_decl.len(), String::new()));
                        }
                        edits.push((paste_off..paste_off, format!("{donor_decl} ")));
                        outputs.push((
                            format!("{label}-{}-{form:?}", if is_move { "move" } else { "add" }),
                            apply_edits(&source, edits),
                        ));
                    }
                }
                outputs
            });
            for (tag, edited) in &compiled {
                clang_compile_and_run(&scratch, tag, edited, compat);
            }
        }
    }
}
