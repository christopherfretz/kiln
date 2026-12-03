//! WP-4032 L-tag, L-kept and PP1 regressions.

use super::*;

#[path = "review.rs"]
mod review;

type Edit<'a> = (&'a str, &'a str, TagProbeScope);

fn probe_view<'a>(
    unit: &Unit,
    new: &[(TagProbeScope, &str, bool)],
    moves: &[Edit<'_>],
    ns: &'a mut Vec<NewNs>,
    add: &'a mut Vec<(NsRef, DeclId)>,
    remove: &'a mut Vec<(NsRef, DeclId)>,
) -> NsCounterfactual<'a> {
    ns.extend(new.iter().map(|&(parent, name, inline)| NewNs {
        parent: parent.resolve(unit),
        name: unit.sym(name),
        inline,
    }));
    for &(from, name, to) in moves {
        let d = unit.decl(from, name);
        remove.push((NsRef::Real(unit.ns(from)), d));
        add.push((to.resolve(unit), d));
    }
    NsCounterfactual { new_ns: ns, add, remove, ..Default::default() }
}

fn found_count(unit: &Unit, scope: &str, name: &str) -> usize {
    lookup_in_namespace(
        &unit.ast,
        NsRef::Real(unit.ns(scope)),
        unit.id(name),
        &NsCounterfactual::NONE,
    )
    .unwrap()
    .found
    .len()
}

#[test]
fn kept_elaborated_uses_refuse_live_tag_changes() {
    use TagProbeScope::R;
    type Case<'a> = (&'a str, &'a str, Edit<'a>, &'a str, usize, usize);
    let cases: &[Case<'_>] = &[
        (
            "KD1",
            "struct Plain; namespace T {} namespace N { void h(struct Plain*); }",
            ("", "Plain", R("T")),
            "N",
            0,
            1,
        ),
        (
            "KD2",
            "void g(struct Plain*); namespace W {} namespace N { void h(struct Plain*); }",
            ("", "g", R("W")),
            "N",
            0,
            1,
        ),
        (
            "KD3",
            "namespace T {} namespace S { struct Plain; } namespace T { namespace N { void h(struct Plain*); } }",
            ("S", "Plain", R("T")),
            "T::N",
            1,
            0,
        ),
        (
            "KD4",
            "namespace T { struct Plain; void h(struct Plain*); } namespace W {}",
            ("T", "Plain", R("W")),
            "T",
            1,
            1,
        ),
        (
            "kept using-directive",
            "namespace U { struct Plain; } namespace N { using namespace U; void h(struct Plain*); } namespace W {}",
            ("U", "Plain", R("W")),
            "N",
            1,
            1,
        ),
    ];
    for &(label, src, edit, scope, original, pasted_early) in cases {
        let unit = parse(src);
        let (mut ns, mut add, mut remove) = (Vec::new(), Vec::new(), Vec::new());
        let cf = probe_view(&unit, &[], &[edit], &mut ns, &mut add, &mut remove);
        let placements = moved_sources(&unit, &cf).expect("spellable edit");
        assert_eq!(found_count(&unit, scope, "Plain"), original, "{label}");
        let early = parse(&placements[0]);
        assert_eq!(found_count(&early, scope, "Plain"), pasted_early, "{label}");
        // The lookup in KD4 and the directive case still finds one
        // declaration, but that declaration belongs to the kept use.
        if matches!(label, "KD4" | "kept using-directive") {
            assert!(early.qi(scope, "Plain").ends_with(" own"), "{label}");
        }
        kiln_ast::ns_lookup::view_tally();
        let r = lookup_in_namespace(&unit.ast, R(scope).resolve(&unit), unit.id("Plain"), &cf);
        let rules = kiln_ast::ns_lookup::view_tally();
        assert!(matches!(r, Err(NsViewError::Unanswerable(_))), "{label}: {r:?}");
        assert!(
            rules.iter().any(|&(key, _)| key == "-layout:elaborated-tag"),
            "{label}: {rules:?}"
        );
    }
}

#[test]
fn complete_macro_in_a_body_does_not_taint_an_unrelated_tag() {
    let u = parse(
        "#define CHECK(x) static_assert(x)\nstruct Other {};\n         namespace S { void f() { CHECK(1); } } namespace T {}",
    );
    let (add, remove) = move_view(&u, "S", "T", &["f"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert_eq!(u.qc("T", "Other", &cf), "");
}

#[test]
fn plain_run_checks_real_directives_and_macro_boundaries() {
    use TagProbeScope::{N, R};
    type Case<'a> = (&'a str, &'a [(&'a str, &'a str)], &'a str, bool);
    let include = &[("arg.inc", "struct Plain*\n")];
    let member = &[("mem.inc", "struct Plain* p;\n")];
    let defines = &[("def.inc", "#define PL struct Plain\n")];
    let cases: &[Case<'_>] = &[
        (
            "namespace T {} struct Plain {}; namespace S { void f(\n#include \"arg.inc\"\n); }",
            include,
            "f",
            false,
        ),
        (
            "namespace T {} struct Plain {}; namespace S { struct C {\n#include \"mem.inc\"\n}; }",
            member,
            "C",
            false,
        ),
        (
            "namespace T {} struct Plain {}; namespace S { void f(\n#include \"arg.inc\"\n); }",
            include,
            "f",
            true,
        ),
        (
            "namespace T {} struct Plain {}; namespace S { void f(\n#include \"def.inc\"\nPL*); }",
            defines,
            "f",
            false,
        ),
        (
            "namespace T {} namespace S { void f(\n#ifdef LATE\nstruct Fresh*\n#else\nint\n#endif\n); }\n#define LATE\nnamespace T {}",
            &[],
            "f",
            false,
        ),
        (
            "namespace T {} namespace S { void f(\n#pragma clang diagnostic push\nint\n); }",
            &[],
            "f",
            false,
        ),
        ("#define TWO void f(); void g();\nnamespace T {} namespace S { TWO }", &[], "f", false),
        ("#define TWO void f(); void g();\nnamespace T {} namespace S { TWO }", &[], "g", false),
    ];
    for &(src, headers, name, new) in cases {
        let unit = parse_checked_with_headers(src, true, headers).expect("valid source");
        let (mut ns, mut add, mut remove) = (Vec::new(), Vec::new(), Vec::new());
        let fresh = [(R("T"), "Fresh", false)];
        let dst = if new { N(0) } else { R("T") };
        let cf = probe_view(
            &unit,
            if new { &fresh } else { &[] },
            &[("S", name, dst)],
            &mut ns,
            &mut add,
            &mut remove,
        );
        let answer = lookup_in_namespace(&unit.ast, dst.resolve(&unit), unit.id("Plain"), &cf);
        assert_eq!(answer, Err(NsViewError::NotPlainText(unit.decl("S", name))), "{src}");
    }
    // Hashes in literal/comment text and complete invocations are plain.
    let unit = parse(
        "#define DECL void f();\nnamespace T {} namespace S { DECL\n         void g() { const char* s = R\"(\n#include \"eschew\"\n)\"; /* #if */ } }",
    );
    let (add, remove) = move_view(&unit, "S", "T", &["f", "g"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert!(unit.qc("T", "f", &cf).ends_with(" own"));
    assert!(unit.qc("T", "g", &cf).ends_with(" own"));
}

#[derive(Clone, Copy)]
enum TagAnswer {
    Compare,
    Refuse,
    NotPlainText,
    Either,
}

fn check_probe(
    label: &str,
    src: &str,
    headers: &[(&str, &str)],
    new: &[(TagProbeScope, &str, bool)],
    moves: &[Edit<'_>],
    queries: &[(TagProbeScope, &str)],
    expected: TagAnswer,
) {
    let unit = parse_checked_with_headers(src, true, headers)
        .unwrap_or_else(|errors| panic!("{label}: {errors:?}"));
    let (mut ns, mut add, mut remove) = (Vec::new(), Vec::new(), Vec::new());
    let cf = probe_view(&unit, new, moves, &mut ns, &mut add, &mut remove);
    for &(at, name) in queries {
        let at = at.resolve(&unit);
        let answer = lookup_in_namespace(&unit.ast, at, unit.id(name), &cf);
        match expected {
            TagAnswer::Compare => {
                assert!(answer.is_ok(), "{label}: {name}: {answer:?}");
            }
            TagAnswer::Refuse => {
                assert!(
                    matches!(answer, Err(NsViewError::Unanswerable(_))),
                    "{label}: {name}: {answer:?}"
                );
            }
            TagAnswer::NotPlainText => {
                assert_eq!(answer, Err(NsViewError::NotPlainText(cf.add[0].1)), "{label}: {name}");
            }
            TagAnswer::Either => {}
        }
        if headers.is_empty() {
            assert_view_matches_move(&unit, &cf, at, unit.id(name));
        } else if let Ok(Some(viewed)) = answer.as_ref().map(|r| unit.canonical(r, &cf)) {
            let path = unit.ns_ref_path(at, &cf).expect("a named namespace");
            for src in moved_sources(&unit, &cf).expect("a spellable edit") {
                if let Ok(m) = parse_checked_with_headers(&src, true, headers) {
                    let r = lookup_in_namespace(
                        &m.ast,
                        NsRef::Real(m.ns(&path)),
                        m.id(name),
                        &NsCounterfactual::NONE,
                    )
                    .unwrap();
                    assert_eq!(
                        m.canonical(&r, &NsCounterfactual::NONE),
                        Some(viewed.clone()),
                        "{label}: {src}"
                    );
                }
            }
        }
    }
}

/// D must see every competing type at the end of the unit, including a
/// type not yet visible at the start paste. An unrelated non-type does
/// not prevent this elaborated tag from being declared nearby.
#[test]
fn moves_of_an_elaborated_tag_account_for_every_opening() {
    for other in [
        "struct Fresh {};",
        "using Fresh = int;",
        "typedef int Fresh;",
        "template<class> struct Fresh;",
        "int Fresh();",
        "",
    ] {
        let src = format!(
            "namespace T {{ void k(); }} namespace S {{ void f(struct Fresh*); }} \
             {other} namespace T {{}} namespace T {{ int end; }}"
        );
        let u = parse(&src);
        let (add, remove) = move_view(&u, "S", "T", &["f", "Fresh"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let placements = moved_sources(&u, &cf).expect("tag and carrier");
        assert_eq!(placements.len(), 6, "{other}");
        assert_eq!(placements[0].matches("struct Fresh*").count(), 1);
        assert_eq!(found_count(&parse(&placements[0]), "T", "Fresh"), 1);
        if other.starts_with("int ") || other.is_empty() {
            assert!(u.qc("T", "Fresh", &cf).ends_with(" own"), "{other}");
        } else {
            assert!(matches!(u.qe("T", "Fresh", &cf), NsViewError::Unanswerable(_)), "{other}");
        }
        if other.starts_with("struct ") {
            assert_eq!(found_count(&parse(&placements[1]), "T", "Fresh"), 0);
        }
    }
}

/// M1 and the two tag variants are PP2 counterexamples: moving `S::f` into `T`
/// produces different tokens at the two openings of `T`, and all views refuse
/// with `MacroStateDiffers` (`-layout:macro-state`; WP-4131).
#[test]
fn preprocessing_state_controls_have_different_paste_tokens() {
    for (src, name, macro_name) in [
        (
            "struct PL {};\nnamespace T { void k(); }\nnamespace S { void f(PL*); }\n#define PL struct Fresh\nnamespace T {}",
            "Fresh",
            "PL",
        ),
        (
            "#define PL struct Fresh\nnamespace T { void k(); }\n#undef PL\nstruct PL {};\nnamespace S { void f(PL*); } namespace T {}",
            "Fresh",
            "PL",
        ),
        (
            "namespace T { void k(); }\nnamespace S { void f(); }\n#define f g\nnamespace T {}",
            "g",
            "f",
        ),
    ] {
        let unit = parse(src);
        let (add, remove) = move_view(&unit, "S", "T", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let placements = moved_sources(&unit, &cf).unwrap();
        let early = found_count(&parse(&placements[0]), "T", name);
        let late = found_count(&parse(&placements[1]), "T", name);
        assert_ne!(early, late, "{src}");

        let expected = NsViewError::MacroStateDiffers(unit.sym(macro_name));
        kiln_ast::ns_lookup::view_tally();
        assert_eq!(
            lookup_in_namespace(&unit.ast, NsRef::Real(unit.ns("T")), unit.id(name), &cf),
            Err(expected),
            "{src}"
        );
        let tally = kiln_ast::ns_lookup::view_tally();
        assert!(
            tally.iter().any(|&(r, _)| r == "-layout:macro-state"),
            "expected -layout:macro-state tally for {src}: {tally:?}"
        );
        assert_eq!(
            resolve_ns_path(&unit.ast, &cf, NsRef::Real(unit.ast.tu), &[unit.sym("T")]),
            Err(expected),
            "{src}"
        );
        assert_eq!(ns_closure(&unit.ast, NsRef::Real(unit.ns("T")), &cf), Err(expected), "{src}");
    }
}

#[test]
#[allow(clippy::too_many_lines)] // The review cases form one set.
fn round_three_macros_probes() {
    use TagProbeScope::R;
    let mv = |f: &'static str, t: &'static str| [(f, "f", R(t))];
    let tq = |t: &'static str| [(R(t), "Plain")];
    let none: &[(&str, &str)] = &[];
    let probe = |label, src, answer| {
        check_probe(label, src, none, &[], &mv("S", "T"), &tq("T"), answer);
    };
    // Controls: macro-free, accepted.
    probe(
        "C0_ctrl",
        "struct Plain {};\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    // Macro defined in a header, invoked in the moved declaration.
    check_probe(
        "MH1_hdr_macro",
        "#include \"pl.h\"\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PL*); }\nnamespace T { }\n",
        &[("pl.h", "#define PL struct Plain\n")],
        &[],
        &mv("S", "T"),
        &tq("T"),
        TagAnswer::Refuse,
    );
    // Command-line style (top of file).
    probe(
        "MD1_cmdline",
        "#define PL struct Plain\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PL*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // Function-like macro whose argument is the tag.
    probe(
        "MF1_fnlike_arg",
        "#define PTR(x) x*\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PTR(struct Plain)); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // Macro expanding to another macro.
    probe(
        "MN1_nested",
        "#define B2 struct Plain\n#define A2 B2\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(A2*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // _Pragma in the declaration, tag written directly.
    probe(
        "MP1_pragma_direct",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(_Pragma(\"GCC diagnostic push\") struct Plain*); }\nnamespace T { }\n",
        TagAnswer::NotPlainText,
    );
    // _Pragma inside the macro with the tag.
    probe(
        "MP2_pragma_macro",
        "#define PP _Pragma(\"GCC diagnostic push\") struct Plain _Pragma(\"GCC diagnostic pop\")\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PP*); }\nnamespace T { }\n",
        TagAnswer::NotPlainText,
    );
    // Tag in a template argument through a macro.
    probe(
        "MT1_targ",
        "#define PL struct Plain\ntemplate <class X> struct Box {};\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(Box<PL>*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "MT2_targ_fnlike",
        "#define ID(x) x\ntemplate <class X> struct Box {};\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(Box<ID(struct Plain)>*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // Macro in a different declaration of the moved group (g carries it, f is clean).
    check_probe(
        "MG1_group",
        "#define PL struct Plain\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(int); void g(PL*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T")), ("S", "g", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    // Macro as the first token of the declaration.
    probe(
        "MS1_first_token",
        "#define PL struct Plain\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { PL* f(); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // Macro as the last token of the declaration.
    probe(
        "ML1_last_token",
        "#define PLP struct Plain*)\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PLP; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
}

#[test]
#[allow(clippy::too_many_lines)] // The review cases form one set.
fn round_three_layout_probes() {
    use TagProbeScope::R;
    let mv = |f: &'static str, t: &'static str| [(f, "f", R(t))];
    let tq = |t: &'static str| [(R(t), "Plain")];
    let none: &[(&str, &str)] = &[];
    let probe = |label, src, answer| {
        check_probe(label, src, none, &[], &mv("S", "T"), &tq("T"), answer);
    };
    // 1. Tag first declared by an elaborated-type-specifier in a function parameter at namespace scope.
    probe(
        "P1a_param_before",
        "void g(struct Plain*);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P1b_param_after",
        "namespace T { void k(); }\nvoid g(struct Plain*);\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 1c. The carrier before T moves away in the same view (to W).
    check_probe(
        "P1c_carrier_moves_away",
        "void g(struct Plain*);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("W"), "Plain"), (R(""), "Plain")],
        TagAnswer::Refuse,
    );
    // 1d. Same, with a later definition keeping ::Plain alive.
    check_probe(
        "P1d_carrier_moves_away_def_after",
        "void g(struct Plain*);\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R(""), "Plain")],
        TagAnswer::Refuse,
    );
    // 1e. Carrier is a variable.
    check_probe(
        "P1e_var_carrier_moves",
        "struct Plain* gp;\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "gp", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "Plain")],
        TagAnswer::Refuse,
    );
    // 1f. Carrier in an enclosing namespace E of T moves out.
    check_probe(
        "P1f_encl_carrier_moves",
        "namespace E { void g(struct Plain*); namespace T { void k(); } namespace S { void f(struct Plain*); } namespace T { } }\nnamespace W { }\n",
        none,
        &[],
        &[("E", "g", R("W")), ("E::S", "f", R("E::T"))],
        &[(R("E::T"), "Plain")],
        TagAnswer::Refuse,
    );
    // 2. Tag first declared in a template parameter list.
    probe(
        "P2a_tparam_before",
        "template <struct Plain* P> void g();\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P2b_tparam_after",
        "namespace T { void k(); }\ntemplate <struct Plain* P> void g();\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P2c_tparam_default_carrier_moves",
        "template <class X = struct Plain> void g();\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    // 3. using-declaration before / after first(T).
    probe(
        "P3a_usingdecl_before",
        "namespace U { struct Plain {}; }\nusing U::Plain;\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P3b_usingdecl_after",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nusing U::Plain;\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P3c_usingdecl_in_S",
        "namespace U { struct Plain {}; }\nnamespace T { void k(); }\nnamespace S { using U::Plain; void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 4. Keys.
    probe(
        "P4a_union_after",
        "namespace T { void k(); }\nunion Plain { int i; };\nnamespace S { void f(union Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P4b_union_before",
        "union Plain { int i; };\nnamespace T { void k(); }\nnamespace S { void f(union Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P4c_enum_after",
        "namespace T { void k(); }\nenum Plain { e0 };\nnamespace S { void f(enum Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P4d_enum_before",
        "enum Plain { e0 };\nnamespace T { void k(); }\nnamespace S { void f(enum Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P4e_class_key",
        "namespace T { void k(); }\nclass Plain {};\nnamespace S { void f(class Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 5. Opaque enum declaration.
    probe(
        "P5a_opaque_before",
        "enum Plain : int;\nnamespace T { void k(); }\nenum Plain : int { e0 };\nnamespace S { void f(enum Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P5b_opaque_after",
        "namespace T { void k(); }\nenum Plain : int;\nnamespace S { void f(enum Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P5c_opaque_moved",
        "namespace T { void k(); }\nnamespace S { enum Plain : int; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "Plain", R("T"))],
        &tq("T"),
        TagAnswer::Compare,
    );
    probe(
        "P5d_enum_class_after",
        "namespace T { void k(); }\nenum class Plain : int;\nnamespace S { void f(enum Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 6. Lambda in a default argument.
    probe(
        "P6a_lambda_param",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(int = [](struct Plain* p) { return 0; }(nullptr)); }\nnamespace T { }\n",
        TagAnswer::Either,
    );
    probe(
        "P6b_lambda_body",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(int = [] { struct Plain* p = nullptr; return p ? 1 : 0; }()); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P6c_lambda_ret",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(int = [] () -> struct Plain* { return nullptr; }() ? 1 : 0); }\nnamespace T { }\n",
        TagAnswer::Either,
    );
    check_probe(
        "P6d_lambda_param_fresh",
        "namespace T { void k(); }\nnamespace S { void f(int = [](struct Fresh* p) { return 0; }(nullptr)); }\nnamespace T { }\n",
        none,
        &[],
        &mv("S", "T"),
        &[(R("T"), "Fresh"), (R("S"), "Fresh"), (R(""), "Fresh")],
        TagAnswer::Either,
    );
    // 7. Requires-clause.
    probe(
        "P7a_requires_expr_param",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> requires requires(struct Plain* p) { p; } void f(); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P7b_trailing_requires",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> void f() requires (sizeof(struct Plain*) > 0); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 8. Inline namespace declared after first(T) brings the tag into the enclosing namespace.
    probe(
        "P8a_inline_after",
        "namespace T { void k(); }\ninline namespace V { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P8b_inline_before_tag_after",
        "inline namespace V { }\nnamespace T { void k(); }\ninline namespace V { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P8c_inline_before_ctrl",
        "inline namespace V { struct Plain {}; }\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    check_probe(
        "P8d_inline_in_encl",
        "namespace E { namespace T { void k(); } inline namespace V { struct Plain {}; } namespace S { void f(struct Plain*); } namespace T { } }\n",
        none,
        &[],
        &mv("E::S", "E::T"),
        &tq("E::T"),
        TagAnswer::Refuse,
    );
    // 9. Unnamed namespace.
    check_probe(
        "P9a_unnamed_encl",
        "namespace { struct Plain {}; namespace T { void k(); } }\nnamespace S { void f(struct Plain*); }\nnamespace { namespace T { } }\n",
        none,
        &[],
        &mv("S", "::T"),
        &tq("::T"),
        TagAnswer::Either,
    );
    probe(
        "P9b_unnamed_after",
        "namespace T { void k(); }\nnamespace { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 10. extern "C++" block.
    probe(
        "P10a_extern_cxx_after",
        "namespace T { void k(); }\nextern \"C++\" { struct Plain {}; }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P10b_extern_cxx_carrier",
        "extern \"C++\" { void g(struct Plain*); }\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Compare,
    );
    probe(
        "P10c_extern_cxx_in_S",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { extern \"C++\" void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    // 11. Module declaration (if supported).
    probe(
        "P11_module",
        "export module m;\nnamespace T { void k(); }\nexport struct Plain {};\nexport namespace S { void f(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Either,
    );
    // 12. Tag moves with its carrier, but an outer tag is declared between the openings.

    check_probe(
        "K3_moves_with_outer_before",
        "struct Fresh;\nnamespace T { void k(); }\nnamespace S { struct Fresh; void f(struct Fresh*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Fresh")],
        TagAnswer::Refuse,
    );
    // 13. Elaborated tag in a moved class's mem-initializer / NSDMI.
    check_probe(
        "P13a_nsdmi",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { void* p = (struct Plain*)nullptr; }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    check_probe(
        "P13b_ctor_init",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { void* p; C() : p((struct Plain*)nullptr) {} }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Either,
    );
    check_probe(
        "P13c_ctor_init_fresh",
        "namespace T { void k(); }\nnamespace S { struct C { void* p; C() : p((struct Fresh*)nullptr) {} }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &[(R("T"), "Fresh")],
        TagAnswer::Either,
    );
    // 14. Concept / alias / variable template.
    probe(
        "P14a_concept",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> concept f = sizeof(struct Plain*) > 0; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P14b_alias",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { using f = struct Plain*; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P14c_alignas",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { alignas(struct Plain*) char f; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P14d_static_assert_in_class",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { static_assert(sizeof(struct Plain*) > 0); }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    probe(
        "P14e_decltype",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { decltype((struct Plain*)nullptr) f; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P14f_explicit_spec",
        "namespace T { template <class X> void g(X); void k(); }\nstruct Plain {};\ntemplate <> void T::g<struct Plain*>(struct Plain*);\nnamespace T { }\n",
        none,
        &[],
        &[],
        &tq("T"),
        TagAnswer::Compare,
    );
    check_probe(
        "P14g_friend_in_class",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { friend struct Plain; }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Either,
    );
    probe(
        "P14h_class_template_arg",
        "template <class X> struct Box {};\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { Box<struct Plain> f; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P14i_noexcept_fn_tmpl",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> void f() noexcept(sizeof(struct Plain*) > 0); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P14j_explicit_bool",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { explicit(sizeof(struct Plain*) > 0) C(int); }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    probe(
        "P14k_enum_base",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { enum f : decltype(sizeof(struct Plain*)) { z }; }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    check_probe(
        "P14l_bitfield",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { struct C { int b : sizeof(struct Plain*); }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &tq("T"),
        TagAnswer::Refuse,
    );
    probe(
        "P14m_deduction_guide",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> struct f { f(X); }; f(struct Plain*) -> f<int>; }\nnamespace T { }\n",
        TagAnswer::Either,
    );
    probe(
        "P14n_var_template",
        "namespace T { void k(); }\nstruct Plain {};\nnamespace S { template <class X> constexpr int f = sizeof(struct Plain*); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
    probe(
        "P14o_ttp_default",
        "template <class> struct Box {};\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { template <template <class = struct Plain> class X = Box> void f(); }\nnamespace T { }\n",
        TagAnswer::Refuse,
    );
}

#[test]
fn surviving_tag_witness_must_keep_each_carrier() {
    use TagProbeScope::R;
    for (carrier, name) in [
        ("void carrier(struct Plain*);", "carrier"),
        ("struct Plain* carrier;", "carrier"),
        ("#define TAG struct Plain\nTAG* carrier;", "carrier"),
        ("typedef struct Plain* Ptr;", "Ptr"),
        ("using Alias = struct Plain*;", "Alias"),
        ("template<class X = struct Plain> void carrier();", "carrier"),
        ("struct Carrier { struct Plain* p; };", "Carrier"),
    ] {
        let src = format!(
            "{carrier} namespace T {{ void f(long); }} struct Plain {{}}; \
             namespace S {{ void f(struct Plain*); }} namespace W {{}}"
        );
        let u = parse(&src);
        let (mut ns, mut add, mut remove) = (Vec::new(), Vec::new(), Vec::new());
        let cf = probe_view(
            &u,
            &[],
            &[("", name, R("W")), ("S", "f", R("T"))],
            &mut ns,
            &mut add,
            &mut remove,
        );
        let placements = moved_sources(&u, &cf).expect("spellable carrier move");
        let early = parse_checked(&placements[0], true)
            .unwrap_or_else(|e| panic!("carrier {carrier}: {e:?}\n{}", placements[0]));
        assert_eq!(found_count(&early, "T", "Plain"), 1, "{carrier}");
        for (scope, name) in [("T", "Plain"), ("", "Plain"), ("T", "f")] {
            // The last query exercises E1 through the conflict check.
            let x = lookup_in_namespace(&u.ast, R(scope).resolve(&u), u.id(name), &cf);
            assert!(matches!(x, Err(NsViewError::Unanswerable(_))), "{carrier}: {name}: {x:?}");
            assert_eq!(
                lookup_in_namespace(&u.ast, R(scope).resolve(&u), u.id(name), &cf),
                x,
                "a later query on the same AST preserves the refusal",
            );
        }
    }
}

#[test]
fn declaration_in_kept_text_before_the_edit_front_is_unchanged() {
    let u = parse(
        "namespace N { void h(struct Plain*); } \
         namespace S { struct Plain; } namespace N { inline namespace I {} }",
    );
    let (add, remove) = move_view(&u, "S", "N::I", &["Plain"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert_eq!(u.qc("N::I", "Plain", &cf), "Plain@1 own");
    assert!(u.qc("N", "Plain", &cf).contains("Plain@1 own"));
}

#[test]
fn kept_tag_lookup_can_change_when_its_base_is_rebound() {
    let u = parse(
        "struct Base {}; namespace N { struct Base { struct Plain; }; \
         struct D : Base { void f(struct Plain*); }; } namespace T {}",
    );
    let (add, remove) = move_view(&u, "N", "T", &["Base"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let moved = moved_sources(&u, &cf).expect("spellable base move");
    assert_eq!(found_count(&u, "N", "Plain"), 0);
    assert_eq!(found_count(&parse(&moved[0]), "N", "Plain"), 1);
    assert!(matches!(u.qe("N", "Plain", &cf), NsViewError::Unanswerable(_)));
}

#[test]
fn macro_elaborated_use_keeps_tag_set_but_changes_overload_grouping() {
    let u = parse(
        "struct Plain {};\n#define ARG struct Plain*\n         namespace S { void f(ARG); }         namespace T { struct Plain; void f(Plain*); }",
    );
    let (add, remove) = move_view(&u, "S", "T", &["f"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let placements = moved_sources(&u, &cf).unwrap();
    assert_eq!(found_count(&parse(&placements[0]), "T", "f"), 2);
    assert_eq!(found_count(&parse(&placements[1]), "T", "f"), 1);
    assert_eq!(u.qc("T", "Plain", &cf), "Plain@3 own");
    assert!(matches!(u.qe("T", "f", &cf), NsViewError::Unanswerable(_)));
}

#[test]
fn absent_elaborated_evidence_refuses_kept_tag_queries_after_a_cut() {
    let unit = parse_with("struct Plain; namespace N { void f(struct Plain*); }", false);
    let remove = [(NsRef::Real(unit.ast.tu), unit.decl("", "Plain"))];
    let cf = NsCounterfactual { remove: &remove, ..Default::default() };
    assert_eq!(unit.qe("N", "Plain", &cf), NsViewError::MacroStateUnknown);
}

#[test]
fn a_kept_ancestor_directive_can_rebind_after_a_layout_edit() {
    for found in [false, true] {
        let (good, bad) = if found { ("struct Plain {};", "") } else { ("", "struct Plain {};") };
        let src = format!(
            "namespace Good {{ {good} }} namespace Bad {{ {bad} }} namespace A = Good; \
             namespace S {{ namespace A = ::Bad; }} \
             namespace N {{ using namespace A; namespace Child {{ void h(struct Plain*); }} }}"
        );
        let u = parse(&src);
        let (add, remove) = move_view(&u, "S", "N", &["A"]);
        let moved = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let new = [NewNs { parent: NsRef::Real(u.ns("N")), name: u.sym("A"), inline: false }];
        let created = NsCounterfactual { new_ns: &new, ..Default::default() };
        assert_eq!(found_count(&u, "N::Child", "Plain"), usize::from(!found));
        // Creating an empty N::A matters only when the old directive
        // found Plain. Moving S::A swaps the two namespaces either way.
        for cf in [Some(&moved), found.then_some(&created)].into_iter().flatten() {
            let rewrite = moved_sources(&u, cf).expect("spellable layout");
            assert_eq!(found_count(&parse(&rewrite[0]), "N::Child", "Plain"), usize::from(found));
            let at = NsRef::Real(u.ns("N::Child"));
            let answer = lookup_in_namespace(&u.ast, at, u.id("Plain"), cf);
            assert!(
                matches!(answer, Err(NsViewError::Unanswerable(_))),
                "{src}, created namespaces={}: {answer:?}",
                cf.new_ns.len()
            );
        }
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn pp2_pp3_macro_state_and_position_builtins_across_ns_views() {
    // 1. Header included inside destination B redefines T -> PP2 refuses across all views.
    {
        let u = parse_checked_with_headers(
            "#define T int\nnamespace A { void f(T); }\nnamespace B {\n#include \"redef.h\"\n}\n",
            true,
            &[("redef.h", "#undef T\n#define T long\nvoid g(T);\n")],
        )
        .unwrap();
        let (add, remove) = move_view(&u, "A", "B", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let expected = NsViewError::MacroStateDiffers(u.sym("T"));
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("f"), &cf),
            Err(expected)
        );
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("B")]),
            Err(expected)
        );
        assert_eq!(ns_closure(&u.ast, NsRef::Real(u.ns("B")), &cf), Err(expected));
    }

    // 2. Identical redefinition between namespaces -> still answers!
    {
        let u = parse(
            "#define T int\nnamespace A { void f(T); }\n#undef T\n#define T int\nnamespace B { void g(); }\n",
        );
        let (add, remove) = move_view(&u, "A", "B", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert!(u.qc("B", "f", &cf).ends_with(" own"));
        assert_view_matches_move(&u, &cf, NsRef::Real(u.ns("B")), u.id("f"));
    }

    // 3. New destination namespace under B when macro changes between A and B -> refuses.
    {
        let u = parse(
            "#define T int\nnamespace A { void f(T); }\n#undef T\n#define T long\nnamespace B { void g(); }\n",
        );
        let f_decl = u.decl("A", "f");
        let new = [NewNs { parent: NsRef::Real(u.ns("B")), name: u.sym("Sub"), inline: false }];
        let add = [(NsRef::New(0), f_decl)];
        let remove = [(NsRef::Real(u.ns("A")), f_decl)];
        let cf =
            NsCounterfactual { new_ns: &new, add: &add, remove: &remove, ..Default::default() };
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::New(0), u.id("f"), &cf),
            Err(NsViewError::MacroStateDiffers(u.sym("T")))
        );
    }

    // 4. Moving into global scope `::` when a macro defined in the file is used -> refuses
    //    (byte 0 of `::` precedes `#define T int`).
    {
        let u = parse("#define T int\nnamespace A { void f(T); }\n");
        let f_decl = u.decl("A", "f");
        let add = [(NsRef::Real(u.ast.tu), f_decl)];
        let remove = [(NsRef::Real(u.ns("A")), f_decl)];
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ast.tu), u.id("f"), &cf),
            Err(NsViewError::MacroStateDiffers(u.sym("T")))
        );
    }

    // 5. PP3: Position builtins (__LINE__, __COUNTER__, __FILE__) in moved decls.
    for src in [
        "namespace A { void f(int (*)[__LINE__]); }\nnamespace B {}\n",
        "namespace A { void f(int (*)[__COUNTER__ + 1]); }\nnamespace B {}\n",
        "#define CNT (__COUNTER__ + 1)\nnamespace A { void f(int (*)[CNT]); }\nnamespace B {}\n",
        "namespace A { constexpr const char* f = __FILE__; }\nnamespace B {}\n",
    ] {
        let u = parse(src);
        let (add, remove) = move_view(&u, "A", "B", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        kiln_ast::ns_lookup::view_tally();
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("f"), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        let tally = kiln_ast::ns_lookup::view_tally();
        assert!(
            tally.iter().any(|&(r, _)| r == "-layout:position-builtin"),
            "expected -layout:position-builtin for {src}: {tally:?}"
        );
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("B")]),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        assert_eq!(
            ns_closure(&u.ast, NsRef::Real(u.ns("B")), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
    }

    // 6. PP3: Removing a declaration expanding __COUNTER__ refuses even with no add.
    {
        let u = parse(
            "namespace A { constexpr int a = __COUNTER__; }\nnamespace B { constexpr int b = __COUNTER__; }\n",
        );
        let a_decl = u.decl("A", "a");
        let remove = [(NsRef::Real(u.ns("A")), a_decl)];
        let cf = NsCounterfactual { remove: &remove, ..Default::default() };
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("b"), &cf),
            Err(NsViewError::PositionBuiltin)
        );
    }

    // 7. PP3: Stationary __LINE__ shifted by cut or paste refuses across all views,
    //    while __BASE_FILE__ and `#x` stringize operands still answer accurately.
    for src in [
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { void kept(char (*)[__LINE__]); }\n",
        "namespace B {\nvoid kept(char (*)[__LINE__]);\n}\nnamespace A {\nvoid\nmoved();\n}\n",
    ] {
        let u = parse(src);
        let (add, remove) = move_view(&u, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("kept"), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("B")]),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        assert_eq!(
            ns_closure(&u.ast, NsRef::Real(u.ns("B")), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
    }

    for src in [
        "namespace A { constexpr const char* f = __BASE_FILE__; }\nnamespace B {}\n",
        "#define STR(x) #x\n#define T int\nnamespace A { constexpr const char* f = STR(T); }\n#undef T\n#define T long\nnamespace B {}\n",
    ] {
        let u = parse(src);
        let (add, remove) = move_view(&u, "A", "B", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert!(u.qc("B", "f", &cf).ends_with(" own"), "{src}");
        assert_view_matches_move(&u, &cf, NsRef::Real(u.ns("B")), u.id("f"));
    }

    // 8. WP-4177: Kept __LINE__ inside verified safe function bodies, verified safe
    //    default function arguments, or shielded behind `#line` accepts across all
    //    namespace views, while soundness negative twins keep refusing.
    for src in [
        // Safe non-constexpr function body after cut and paste.
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { int kept() { return __LINE__; } }\n",
        // Safe non-constexpr default function argument after cut and paste.
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { void kept(int line = __LINE__); }\n",
        // Kept signature __LINE__ shielded behind `#line 100`.
        "namespace A {\nvoid\nmoved();\n}\nnamespace B {}\n#line 100\nnamespace C { void kept(char (*)[__LINE__]); }\n",
    ] {
        let u = parse(src);
        let (add, remove) = move_view(&u, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert!(u.qc("B", "moved", &cf).ends_with(" own"), "{src}");
        assert_view_matches_move(&u, &cf, NsRef::Real(u.ns("B")), u.id("moved"));
        assert!(resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("B")]).is_ok());
        assert!(ns_closure(&u.ast, NsRef::Real(u.ns("B")), &cf).is_ok());
    }

    for src in [
        // constexpr function body
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { constexpr int kept() { return __LINE__; } }\n",
        // auto deduced-return function body
        "template<int N> struct Tag {};\nnamespace A {\nvoid\nmoved();\n}\nnamespace B { auto kept() { return Tag<__LINE__>{}; } }\n",
        // block-scope extern inside function body
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { void kept() { extern void g(char (*)[__LINE__]); } }\n",
        // default template argument
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { template<int N = __LINE__> struct kept {}; }\n",
        // constexpr function default argument
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { constexpr int kept(int l = __LINE__) { return l; } }\n",
        // __LINE__ in parameter type before default arg
        "namespace A {\nvoid\nmoved();\n}\nnamespace B { void kept(char (*)[__LINE__] = nullptr); }\n",
        // `#line 100` before edit
        "#line 100\nnamespace A {\nvoid\nmoved();\n}\nnamespace B { void kept(char (*)[__LINE__]); }\n",
    ] {
        let u = parse(src);
        let (add, remove) = move_view(&u, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_eq!(
            lookup_in_namespace(&u.ast, NsRef::Real(u.ns("B")), u.id("moved"), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        assert_eq!(
            resolve_ns_path(&u.ast, &cf, NsRef::Real(u.ast.tu), &[u.sym("B")]),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
        assert_eq!(
            ns_closure(&u.ast, NsRef::Real(u.ns("B")), &cf),
            Err(NsViewError::PositionBuiltin),
            "{src}"
        );
    }
}

const COMPILER_POS_SL_STUB: &str = "\
namespace std {
struct source_location {
  struct __impl {
    const char *_M_file_name;
    const char *_M_function_name;
    unsigned _M_line;
    unsigned _M_column;
  };
  const __impl *_M_impl;
  static consteval source_location current(const __impl *p = __builtin_source_location()) {
    return {p};
  }
  constexpr unsigned line() const { return _M_impl->_M_line; }
  constexpr unsigned column() const { return _M_impl->_M_column; }
};
}
constexpr int cur_line(int l = __builtin_LINE()) { return l; }
constexpr unsigned sl_line(std::source_location s = std::source_location::current()) { return s.line(); }
constexpr unsigned sl_col(std::source_location s = std::source_location::current()) { return s.column(); }
";

fn assert_all_four_views_refuse_position_builtin(
    unit: &Unit,
    ns_name: &str,
    cf: &NsCounterfactual<'_>,
    label: &str,
) {
    let target = NsRef::Real(unit.ns(ns_name));
    let checks: [(&str, Result<(), NsViewError>); 4] = [
        ("FriendView::new", kiln_ast::friend_view::FriendView::new(&unit.ast, cf).map(|_| ())),
        (
            "lookup_in_namespace",
            lookup_in_namespace(&unit.ast, target, unit.id("f"), cf).map(|_| ()),
        ),
        (
            "resolve_ns_path",
            resolve_ns_path(&unit.ast, cf, NsRef::Real(unit.ast.tu), &[unit.sym(ns_name)])
                .map(|_| ()),
        ),
        ("ns_closure", ns_closure(&unit.ast, target, cf).map(|_| ())),
    ];
    for (view_name, res) in checks {
        let _ = kiln_ast::ns_lookup::view_tally();
        assert_eq!(
            res,
            Err(NsViewError::PositionBuiltin),
            "{label} ({view_name}): expected PositionBuiltin"
        );
    }
    // Confirm the refusal tally records `-layout:position-builtin`.
    let _ = kiln_ast::ns_lookup::view_tally();
    let _ = lookup_in_namespace(&unit.ast, target, unit.id("f"), cf);
    let tally = kiln_ast::ns_lookup::view_tally();
    assert!(
        tally.iter().any(|&(k, n)| k == "-layout:position-builtin" && n > 0),
        "{label}: expected -layout:position-builtin in tally, got {tally:?}"
    );
}

fn assert_all_four_views_accept(
    unit: &Unit,
    ns_name: &str,
    cf: &NsCounterfactual<'_>,
    label: &str,
) {
    kiln_ast::friend_view::FriendView::new(&unit.ast, cf)
        .unwrap_or_else(|e| panic!("{label}: FriendView::new refused with {e:?}"));
    lookup_in_namespace(&unit.ast, NsRef::Real(unit.ns(ns_name)), unit.id("f"), cf)
        .unwrap_or_else(|e| panic!("{label}: lookup_in_namespace refused with {e:?}"));
    resolve_ns_path(&unit.ast, cf, NsRef::Real(unit.ast.tu), &[unit.sym(ns_name)])
        .unwrap_or_else(|e| panic!("{label}: resolve_ns_path refused with {e:?}"));
    ns_closure(&unit.ast, NsRef::Real(unit.ns(ns_name)), cf)
        .unwrap_or_else(|e| panic!("{label}: ns_closure refused with {e:?}"));
}

#[test]
fn compiler_position_builtins_refuse_all_four_counterfactual_views() {
    // 1. Moved declarations with direct or default-arg compiler position builtins.
    for (label, decl) in [
        ("moved __builtin_LINE()", "void f(char (*)[__builtin_LINE()]);"),
        ("moved __builtin_COLUMN()", "void f(char (*)[__builtin_COLUMN()]);"),
        ("moved __builtin_FILE()", "void f(char (*)[sizeof(__builtin_FILE())]);"),
        ("moved __builtin_FILE_NAME()", "void f(char (*)[sizeof(__builtin_FILE_NAME())]);"),
        (
            "moved std::source_location::current().line()",
            "void f(char (*)[std::source_location::current().line()]);",
        ),
        ("moved cur_line()", "void f(char (*)[cur_line()]);"),
        ("moved sl_line()", "void f(char (*)[sl_line()]);"),
        ("moved sl_col()", "void f(char (*)[sl_col()]);"),
    ] {
        let src = format!("{COMPILER_POS_SL_STUB}namespace A {{ {decl} }}\nnamespace B {{}}\n");
        let unit = parse(&src);
        let (add, remove) = move_view(&unit, "A", "B", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, label);
    }

    // 2. Kept declarations shifted by paste (multi-line and same-line).
    for (label, src) in [
        (
            "kept __builtin_LINE() after paste",
            "namespace A { void moved(); }\nnamespace B {\nvoid f(char (*)[__builtin_LINE()]);\n}\n"
                .to_owned(),
        ),
        (
            "kept same-line __builtin_COLUMN() after paste",
            "namespace A { void moved(); }\nnamespace B { void f(char (*)[__builtin_COLUMN()]); }\n"
                .to_owned(),
        ),
        (
            "kept default-arg cur_line() after paste",
            format!(
                "{COMPILER_POS_SL_STUB}namespace A {{ void moved(); }}\nnamespace B {{ void f(char (*)[cur_line()]); }}\n"
            ),
        ),
        (
            "kept same-line sl_col() after paste",
            format!(
                "{COMPILER_POS_SL_STUB}namespace A {{ void moved(); }}\nnamespace B {{ void f(char (*)[sl_col()]); }}\n"
            ),
        ),
    ] {
        let unit = parse(&src);
        let (add, remove) = move_view(&unit, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, label);
    }

    // 3. Kept same-line __builtin_COLUMN() shifted by remove-only cut.
    {
        let src =
            "namespace A { void moved(); } namespace B { void f(char (*)[__builtin_COLUMN()]); }\n";
        let unit = parse(src);
        let remove = [(NsRef::Real(unit.ns("A")), unit.decl("A", "moved"))];
        let cf = NsCounterfactual { remove: &remove, ..Default::default() };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, "same-line cut-only");
    }

    // 4. Kept same-line __builtin_COLUMN() shifted by generated namespace opening (new_ns).
    {
        let src = "namespace B { void f(char (*)[__builtin_COLUMN()]); }\n";
        let unit = parse(src);
        let new = [NewNs { parent: NsRef::Real(unit.ns("B")), name: unit.sym("C"), inline: false }];
        let cf = NsCounterfactual { new_ns: &new, ..Default::default() };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, "same-line new_ns");
    }

    // 5. Repeated header: cut in first inclusion shifts kept __builtin_LINE() in second inclusion.
    {
        let src = "#include \"h.h\"\n#define SECOND\n#include \"h.h\"\n";
        let header = "\
#ifndef SECOND
namespace A { void\nmoved(); }
#else
namespace B { void f(char (*)[__builtin_LINE()]); }
#endif
";
        let unit = parse_checked_with_headers(src, true, &[("h.h", header)]).unwrap();
        let remove = [(NsRef::Real(unit.ns("A")), unit.decl("A", "moved"))];
        let cf = NsCounterfactual { remove: &remove, ..Default::default() };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, "repeated header cut");
    }
}

#[test]
fn compiler_position_builtins_positive_controls_all_four_views() {
    // 1. Kept compiler position builtins strictly BEFORE all edits (multi-line and same-line)
    //    and kept ordinary __PRETTY_FUNCTION__ without unnamed tags.
    {
        let src = format!(
            "{COMPILER_POS_SL_STUB}\
void early_line(char (*)[__builtin_LINE()]);
void early_col(char (*)[__builtin_COLUMN()]); void early_sl(char (*)[sl_col()]); namespace A {{ void moved(); }}
namespace B {{ void f(int); constexpr int pf() {{ return sizeof(__PRETTY_FUNCTION__); }} }}
"
        );
        let unit = parse(&src);
        let (add, remove) = move_view(&unit, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_all_four_views_accept(&unit, "B", &cf, "strictly before edits");
    }

    // 2. Compiler position builtins in a different unrelated header file (both before and after).
    {
        let src = "\
#include \"before.h\"
namespace A { void moved(); }
namespace B { void f(int); }
#include \"after.h\"
";
        let headers = [
            ("before.h", "void h_before(char (*)[__builtin_LINE()]);\n"),
            ("after.h", "void h_after(char (*)[__builtin_COLUMN()]);\n"),
        ];
        let unit = parse_checked_with_headers(src, true, &headers).unwrap();
        let (add, remove) = move_view(&unit, "A", "B", &["moved"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        assert_all_four_views_accept(&unit, "B", &cf, "unrelated header files");
    }
}

#[test]
#[allow(clippy::too_many_lines)]
fn wp_4177_4178_global_dest_and_rehome_ns_checks() {
    // 1. WP-4177: Global-namespace (`::`) destination accepts kept `__LINE__` in safe
    //    function body, safe default argument, and behind `#line` inside a namespace,
    //    while refusing top-level kept `__LINE__` across all 4 views.
    {
        let src = "\
namespace A { void moved(); }
int body_line() { return __LINE__; }
void darg_line(int l = __LINE__);
namespace Keep {
#line 100
void g(char (*)[__LINE__]);
}
";
        let unit = parse(src);
        let moved = unit.decl("A", "moved");
        let tu = NsRef::Real(unit.ast.tu);
        let cf = NsCounterfactual {
            add: &[(tu, moved)],
            remove: &[(NsRef::Real(unit.ns("A")), moved)],
            ..Default::default()
        };
        assert_all_four_views_accept(&unit, "Keep", &cf, "global_dest_safe_sites");
        assert!(unit.qc("", "moved", &cf).ends_with(" own"));
    }
    {
        let src = "void f(char (*)[__LINE__]);\nnamespace A { void moved(); }\n";
        let unit = parse(src);
        let moved = unit.decl("A", "moved");
        let tu = NsRef::Real(unit.ast.tu);
        let cf = NsCounterfactual {
            add: &[(tu, moved)],
            remove: &[(NsRef::Real(unit.ns("A")), moved)],
            ..Default::default()
        };
        assert_all_four_views_refuse_position_builtin(&unit, "A", &cf, "global_dest_top_level");
    }

    // 2. WP-4178: Re-home-only view without layout evidence refuses MacroStateUnknown.
    {
        let src = "namespace A { int f(); }\nnamespace B {}\n";
        let bare = parse_with(src, false);
        let cf = NsCounterfactual {
            rehome_ns: &[(bare.ns("A"), NsRef::Real(bare.ns("B")))],
            ..Default::default()
        };
        assert_eq!(bare.qe("B", "f", &cf), NsViewError::MacroStateUnknown);
        assert_eq!(
            kiln_ast::friend_view::FriendView::new(&bare.ast, &cf).unwrap_err(),
            NsViewError::MacroStateUnknown
        );
    }

    // 3. WP-4178: Exact reviewer repro — moving `AA` into `X` shifts line 3 -> line 2,
    //    turning 1 merged declaration of `f` into 2 distinct overloads in clang++-19!
    //    Both `__builtin_LINE()` and macro `__LINE__` variants must refuse PositionBuiltin
    //    (note: `FriendView::new` enforces PP1/PP2/PP3 too, while `FriendView::binding`
    //    separately refuses all layout edits with `-F:layout`).
    for (label, tok) in [
        ("rehome_reviewer_repro_builtin_line", "__builtin_LINE()"),
        ("rehome_reviewer_repro_macro_line", "__LINE__"),
    ] {
        let src = format!(
            "namespace X {{\n}}\nnamespace AA {{ void f(char (*)[3]); void f(char (*)[{tok}]); }}\n"
        );
        let unit = parse(&src);
        // Baseline without counterfactual: both declarations of `f` merge into 1 entity.
        let baseline = lookup_in_namespace(
            &unit.ast,
            NsRef::Real(unit.ns("AA")),
            unit.id("f"),
            &NsCounterfactual::NONE,
        )
        .expect("baseline lookup");
        assert_eq!(baseline.found.len(), 1, "{label}: baseline should have 1 merged f");
        let cf = NsCounterfactual {
            rehome_ns: &[(unit.ns("AA"), NsRef::Real(unit.ns("X")))],
            ..Default::default()
        };
        assert_all_four_views_refuse_position_builtin(&unit, "X", &cf, label);
        assert_eq!(
            lookup_in_namespace(&unit.ast, NsRef::Real(unit.ns("AA")), unit.id("f"), &cf),
            Err(NsViewError::PositionBuiltin),
            "{label}: lookup in AA must also refuse PositionBuiltin"
        );
    }

    // 4. WP-4178: Re-home-only view checks PP1, PP2, and PP3 (preprocessor + compiler
    //    position builtins) across all 4 views and accepts clean plain-text moves.
    {
        let src = "namespace A { int f(); }\nnamespace B {}\n";
        let unit = parse(src);
        let cf = NsCounterfactual {
            rehome_ns: &[(unit.ns("A"), NsRef::Real(unit.ns("B")))],
            ..Default::default()
        };
        assert_all_four_views_accept(&unit, "B", &cf, "rehome_clean_move");
        assert_eq!(unit.qc("B", "A", &cf), "A@1 own");
    }
    {
        let src = "namespace A { void f(char (*)[__builtin_LINE()]); }\nnamespace B {}\n";
        let unit = parse(src);
        let cf = NsCounterfactual {
            rehome_ns: &[(unit.ns("A"), NsRef::Real(unit.ns("B")))],
            ..Default::default()
        };
        assert_all_four_views_refuse_position_builtin(&unit, "B", &cf, "rehome_builtin_line");
    }
    {
        let src = "\
#define T int
namespace A { void f(T); }
#undef T
#define T long
namespace B {}
";
        let unit = parse(src);
        let cf = NsCounterfactual {
            rehome_ns: &[(unit.ns("A"), NsRef::Real(unit.ns("B")))],
            ..Default::default()
        };
        assert_eq!(unit.qe("B", "A", &cf), NsViewError::MacroStateDiffers(unit.sym("T")));
        assert_eq!(
            kiln_ast::friend_view::FriendView::new(&unit.ast, &cf).unwrap_err(),
            NsViewError::MacroStateDiffers(unit.sym("T"))
        );
    }
}
