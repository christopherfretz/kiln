//! Differential probes from review of the shared namespace-tag proof.

use super::*;

fn review_probe(
    label: &str,
    src: &str,
    headers: &[(&str, &str)],
    new: &[(TagProbeScope, &str, bool)],
    moves: &[Edit<'_>],
    queries: &[(TagProbeScope, &str)],
) {
    let expected = match label {
        "K6q_qualified_ool_default_arg"
        | "K6r_qualified_ool_class_member"
        | "K6t_qualified_friend_into_qual" => TagAnswer::Refuse,
        "P8e_pragma_op_pop_macro" | "P8e2_pragma_op_pop_macro_ns_scope" => TagAnswer::NotPlainText,
        "macro_start_with_early_tag"
        | "K6q_qualified_ool_default_arg_unrelated"
        | "K6r_qualified_ool_class_member_unrelated" => TagAnswer::Compare,
        _ => TagAnswer::Either,
    };
    check_probe(label, src, headers, new, moves, queries, expected);
}

#[test]
#[allow(clippy::too_many_lines, reason = "the review cases share setup")]
fn round_four_upper_bound() {
    use TagProbeScope::*;
    let none: &[(&str, &str)] = &[];
    let fresh = |s: &'static str, t: &'static str| [(s, "f", R(t)), (s, "Fresh", R(t))];
    let tf = |t: &'static str| [(R(t), "Fresh"), (R(""), "Fresh")];
    // Attack 1: non-types must not block D.
    review_probe(
        "A1a_nontype_fn",
        "void Fresh();\nnamespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1b_nontype_var_in_T",
        "namespace T { void k(); int Fresh; }\nnamespace S { void f(struct Fresh*); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1c_stat_F",
        "struct Plain {};\nint Plain(int);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R(""), "Plain")],
    );
    review_probe(
        "A1c2_stat_D",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nint Fresh(int);\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1j_enumerator",
        "enum { Fresh };\nnamespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1k_namespace_same_name",
        "namespace Fresh { }\nnamespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    // Types on the chain after T's first opening.
    review_probe(
        "A1d_typedef_later",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\ntypedef int Fresh;\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "A1e_alias_tmpl_later",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\ntemplate <class> using Fresh = int;\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "A1f_class_tmpl_encl_later",
        "namespace E { namespace T { void k(); } namespace S { void f(struct Fresh*); } template <class> struct Fresh; namespace T { } }\n",
        none,
        &[],
        &fresh("E::S", "E::T"),
        &[(R("E::T"), "Fresh")],
    );
    review_probe(
        "A1g_dir_in_later_T",
        "namespace U { struct Fresh {}; }\nnamespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nnamespace T { using namespace U; }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "A1h_class_later_global",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nstruct Fresh {};\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1i_usingdecl_later",
        "namespace U { struct Fresh {}; }\nnamespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nusing U::Fresh;\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "A1l_inline_child_of_global_later",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\ninline namespace V { struct Fresh {}; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "A1m_dir_global_to_unnamed_later",
        "namespace T { void k(); }\nnamespace S { void f(struct Fresh*); }\nnamespace { struct Fresh {}; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    // Attack 5: D inside classes.
    review_probe(
        "B5a_dependent_base",
        "namespace T { void k(); }\nnamespace S { template <class X> struct f : X { struct Fresh* p; }; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "B5b_nested_class",
        "namespace T { void k(); }\nnamespace S { struct f { struct In { struct Fresh* p; }; }; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "B5d_template_arg",
        "template <class> struct Box {};\nnamespace T { void k(); }\nnamespace S { Box<struct Fresh> f; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "B5e_base_member",
        "struct B { struct Fresh {}; };\nnamespace T { void k(); }\nnamespace S { struct f : B { struct Fresh* p; }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "B5f_lambda_default",
        "namespace T { void k(); }\nnamespace S { void f(int = [](struct Fresh* p) { return 0; }(nullptr)); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "B5g_noexcept_fresh",
        "namespace T { void k(); }\nnamespace S { void f() noexcept(sizeof(struct Fresh*) > 0); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "B5h_requires_fresh",
        "namespace T { void k(); }\nnamespace S { template <class X> requires (sizeof(struct Fresh*) > 0) void f(); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "B5i_typedef_struct",
        "namespace T { void k(); }\nnamespace S { typedef struct Fresh* f; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "the review cases share setup")]
fn round_four_carriers() {
    use TagProbeScope::*;
    let none: &[(&str, &str)] = &[];
    let qs = [(R("T"), "Plain"), (R("W"), "Plain"), (R(""), "Plain")];
    let tail = "namespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n";
    let carriers: &[(&str, &str, &str)] = &[
        ("C3a_typedef", "typedef struct Plain* PP;\n", "PP"),
        ("C3b_alias", "using PP = struct Plain*;\n", "PP"),
        ("C3c_member", "struct PP { struct Plain* p; };\n", "PP"),
        ("C3d_friend_fn", "struct PP { friend void h(struct Plain*); };\n", "PP"),
        ("C3e_static_mem_fn", "struct PP { static void h(struct Plain*); };\n", "PP"),
        ("C3h_nested_member", "struct PP { struct In { struct Plain* p; }; };\n", "PP"),
        ("C3i_enum_base", "enum PP : decltype(sizeof(struct Plain*)) { e0 };\n", "PP"),
        (
            "C3j_var_template",
            "template <class X> constexpr int PP = sizeof(struct Plain*);\n",
            "PP",
        ),
        ("C3l_concept", "template <class X> concept PP = sizeof(struct Plain*) > 0;\n", "PP"),
        ("C3m_class_tmpl_default", "template <class X = struct Plain> struct PP {};\n", "PP"),
        ("C3n_fn_ret", "struct Plain* PP();\n", "PP"),
        ("C3o_var", "struct Plain* PP;\n", "PP"),
        (
            "C3p_deduction_guide_cls",
            "template <class X> struct PP { PP(X); };\nPP(struct Plain*) -> PP<int>;\n",
            "PP",
        ),
    ];
    for &(label, head, carrier) in carriers {
        let src = format!("{head}{tail}");
        review_probe(label, &src, none, &[], &[("", carrier, R("W")), ("S", "f", R("T"))], &qs);
    }
    // First declaration carried away, a definition before T stays.
    review_probe(
        "C3g_first_carried_def_before",
        "void g(struct Plain*);\nstruct Plain {};\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &qs,
    );
    // Carrier moves into T together with f, tag listed.
    review_probe(
        "C3k_carrier_into_T",
        "void g(struct Plain*);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("T")), ("", "Plain", R("T")), ("S", "f", R("T"))],
        &qs,
    );
    // Carrier moves into T, tag NOT listed.
    review_probe(
        "C3k2_carrier_into_T_unlisted",
        "void g(struct Plain*);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("T")), ("S", "f", R("T"))],
        &qs,
    );
    // Kept carrier, tag declaration itself listed as moved away (by the harness: tag inside the carrier's extent).
    review_probe(
        "C3q_tag_listed_carrier_kept",
        "void g(struct Plain*);\nnamespace T { void k(); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "Plain", R("W")), ("S", "f", R("T"))],
        &qs,
    );
    // E1: frozen with a carried first declaration (attack 4).
    review_probe(
        "E4a_frozen_carried",
        "void g(struct Plain*);\nnamespace T { void k(); void f(int); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "f"), (R("T"), "Plain")],
    );
    review_probe(
        "E4b_frozen_carried_def_after",
        "void g(struct Plain*);\nnamespace T { void k(); void f(int); }\nstruct Plain {};\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "f"), (R("T"), "Plain")],
    );
    review_probe(
        "E4c_frozen_ctrl",
        "struct Plain;\nnamespace T { void k(); void f(int); }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f"), (R("T"), "Plain")],
    );
    review_probe(
        "E4d_frozen_carrier_in_T_ctrl",
        "namespace T { void g(struct Plain*); void f(int); }\nnamespace S { void f(struct ::T::Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f"), (R("T"), "Plain")],
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "the review cases share setup")]
fn round_four_kept() {
    use TagProbeScope::*;
    let none: &[(&str, &str)] = &[];
    review_probe(
        "K6a_dir_in_ancestor",
        "namespace U { }\nnamespace A { using namespace U; namespace N { void h(struct Plain*); } }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("U"))],
        &[(R("A::N"), "Plain"), (R("U"), "Plain")],
    );
    review_probe(
        "K6a2_dir_after_use",
        "namespace U { }\nnamespace A { namespace N { void h(struct Plain*); } using namespace U; }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("U"))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6b_newns_retargets_dir_found",
        "namespace U { struct Plain; }\nnamespace A { namespace N { using namespace U; void h(struct Plain*); } }\n",
        none,
        &[(R("A"), "U", false)],
        &[],
        &[(R("A::N"), "Plain"), (R("A"), "Plain")],
    );
    review_probe(
        "K6c_newns_retargets_ancestor_dir_found",
        "namespace U { struct Plain; }\nnamespace A { using namespace U; namespace N { void h(struct Plain*); } }\n",
        none,
        &[(R("A"), "U", false)],
        &[],
        &[(R("A::N"), "Plain"), (R("A"), "Plain")],
    );
    review_probe(
        "K6d_newns_retargets_dir_declared",
        "namespace U { }\nnamespace A { namespace N { using namespace U; void h(struct Plain*); } }\nnamespace S { struct Plain; }\n",
        none,
        &[(R("A"), "U", false)],
        &[("S", "Plain", N(0))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6d2_newns_retargets_ancestor_declared",
        "namespace U { }\nnamespace A { using namespace U; namespace N { void h(struct Plain*); } }\nnamespace S { struct Plain; }\n",
        none,
        &[(R("A"), "U", false)],
        &[("S", "Plain", N(0))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6d3_newns_inline_declared",
        "namespace A { namespace N { void h(struct Plain*); } }\nnamespace S { struct Plain; }\n",
        none,
        &[(R("A"), "V", true)],
        &[("S", "Plain", N(0))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6f_moved_alias_retargets_dir",
        "namespace U1 { struct Plain; }\nnamespace U2 { }\nnamespace AL = U2;\nnamespace A { namespace AL = U1; namespace N { using namespace AL; void h(struct Plain*); } }\nnamespace W { }\n",
        none,
        &[],
        &[("A", "AL", R("W"))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6f2_added_alias_retargets_dir",
        "namespace U1 { struct Plain; }\nnamespace U2 { }\nnamespace AL = U1;\nnamespace A { namespace N { using namespace AL; void h(struct Plain*); } }\nnamespace W { namespace AL = U2; }\n",
        none,
        &[],
        &[("W", "AL", R("A"))],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6f3_added_ns_retargets_dir",
        "namespace U { struct Plain; }\nnamespace A { namespace N { using namespace U; void h(struct Plain*); } }\nnamespace W { namespace U { } }\n",
        none,
        &[],
        &[],
        &[(R("A::N"), "Plain")],
    );
    review_probe(
        "K6g_nested_reopen_after_paste",
        "namespace T { namespace N { } }\nnamespace T { namespace N { void h(struct Plain*); } }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("T"))],
        &[(R("T::N"), "Plain")],
    );
    review_probe(
        "K6h_found_inline_moved",
        "inline namespace V { struct Plain; }\nnamespace N { void h(struct Plain*); }\nnamespace W { }\n",
        none,
        &[],
        &[("V", "Plain", R("W"))],
        &[(R("N"), "Plain")],
    );
    review_probe(
        "K6i_found_carrier_removed",
        "void g(struct Plain*);\nnamespace N { void h(struct Plain*); }\nnamespace W { }\n",
        none,
        &[],
        &[("", "g", R("W"))],
        &[(R("N"), "Plain"), (R(""), "Plain")],
    );
    review_probe(
        "K6j_before_front",
        "void h(struct Plain*);\nnamespace T { }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("T"))],
        &[(R(""), "Plain"), (R("T"), "Plain")],
    );
    review_probe(
        "K6k_after_front_disjoint",
        "namespace T { }\nnamespace N { void h(struct Plain*); }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("T"))],
        &[(R("N"), "Plain"), (R("T"), "Plain")],
    );
    review_probe(
        "K6l_found_usingdecl_moved",
        "namespace U { struct Plain; }\nnamespace N { using U::Plain; void h(struct Plain*); }\nnamespace W { }\n",
        none,
        &[],
        &[("N", "Plain", R("W"))],
        &[(R("N"), "Plain")],
    );
    review_probe(
        "K6m_readd_elsewhere",
        "namespace A { struct Plain; }\nnamespace B { }\nnamespace A { void h(struct Plain*); }\n",
        none,
        &[],
        &[("A", "Plain", R("B"))],
        &[(R("A"), "Plain"), (R("B"), "Plain")],
    );
    review_probe(
        "K6n_in_dest_after_front_reopen",
        "namespace T { }\nnamespace S { struct Plain; }\nnamespace T { void h(struct Plain*); }\n",
        none,
        &[],
        &[("S", "Plain", R("T"))],
        &[(R("T"), "Plain")],
    );
    review_probe(
        "K6o_kept_found_enclosing_type_added_closer",
        "struct Plain;\nnamespace N { }\nnamespace N { void h(struct Plain*); }\nnamespace S { struct Plain; }\n",
        none,
        &[],
        &[("S", "Plain", R("N"))],
        &[(R("N"), "Plain"), (R(""), "Plain")],
    );
    review_probe(
        "K6p_class_with_base_unrelated_move",
        "struct B { };\nnamespace N { struct D : B { struct Plain* p; }; }\nnamespace S { struct Other; }\nnamespace W { }\n",
        none,
        &[],
        &[("S", "Other", R("W"))],
        &[(R("N"), "Plain"), (R("W"), "Other")],
    );
    review_probe(
        "K6q_qualified_ool_default_arg",
        "namespace N { void f(int); }\nnamespace S { struct Fresh; }\nvoid N::f(int x = sizeof(struct Fresh*)) { }\n",
        none,
        &[],
        &[("S", "Fresh", R("N"))],
        &[(R(""), "Fresh"), (R("N"), "Fresh")],
    );
    review_probe(
        "K6r_qualified_ool_class_member",
        "namespace N { struct C; }\nnamespace S { struct Fresh; }\nstruct N::C { struct Fresh* p; };\n",
        none,
        &[],
        &[("S", "Fresh", R("N"))],
        &[(R(""), "Fresh"), (R("N"), "Fresh")],
    );
    // WP-4055: non-friend out-of-line declarators declare `Fresh` in `N`, so
    // an unrelated move into `W` is answered cleanly instead of refused.
    review_probe(
        "K6q_qualified_ool_default_arg_unrelated",
        "namespace N { void f(int); }\nnamespace S { struct Fresh; }\nnamespace W { }\nvoid N::f(int x = sizeof(struct Fresh*)) { }\n",
        none,
        &[],
        &[("S", "Fresh", R("W"))],
        &[(R(""), "Fresh"), (R("N"), "Fresh"), (R("W"), "Fresh")],
    );
    review_probe(
        "K6r_qualified_ool_class_member_unrelated",
        "namespace N { struct C; }\nnamespace S { struct Fresh; }\nnamespace W { }\nstruct N::C { struct Fresh* p; };\n",
        none,
        &[],
        &[("S", "Fresh", R("W"))],
        &[(R(""), "Fresh"), (R("N"), "Fresh"), (R("W"), "Fresh")],
    );
    // WP-3868 + WP-4055: a qualified friend looks up in `O` while declaring in
    // `L`, so moving `Fresh` into `O` must still be refused.
    review_probe(
        "K6t_qualified_friend_into_qual",
        "namespace O { template<class T> void f(T*); }\nnamespace L { struct A { friend void ::O::f<>(struct Fresh*); }; }\nnamespace S { struct Fresh; }\n",
        none,
        &[],
        &[("S", "Fresh", R("O"))],
        &[(R("L"), "Fresh"), (R("O"), "Fresh")],
    );
    // The leading return type is looked up before the declarator-id
    // qualifier. The trailing return type is inside that lookup scope.
    let source = "namespace N { struct Fresh; struct Fresh* g(); }\n\
                  namespace S { struct Other; }\n\
                  struct Fresh* N::g() { return nullptr; }";
    let Err(errors) = parse_checked(source, true) else {
        panic!("the leading return type introduces a different tag");
    };
    assert!(errors.iter().any(|d| d.contains("differ only in their return type")), "{errors:?}");
    review_probe(
        "qualified_out_of_line_trailing_return",
        &source.replace("struct Fresh* N::g()", "auto N::g() -> struct Fresh*"),
        none,
        &[],
        &[("S", "Other", R("N"))],
        &[(R(""), "Fresh"), (R("N"), "Fresh")],
    );
}

#[test]
#[allow(clippy::too_many_lines, reason = "the review cases share setup")]
fn round_four_macros_pp() {
    use TagProbeScope::*;
    let none: &[(&str, &str)] = &[];
    let tf = |t: &'static str| [(R(t), "Fresh"), (R(""), "Fresh")];
    let fresh = |s: &'static str, t: &'static str| [(s, "f", R(t)), (s, "Fresh", R(t))];
    review_probe(
        "E7b_fnlike_declared",
        "#define PTR(x) x*\nnamespace T { void k(); }\nnamespace S { void f(PTR(struct Fresh)); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh"), (R("T"), "f")],
    );
    review_probe(
        "E7c_one_invocation_two_decls",
        "#define TWO void f(struct Plain*); void g(struct Plain*);\nstruct Plain {};\nnamespace T { void k(); }\nnamespace S { TWO }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "E7c2_one_invocation_two_decls_both",
        "#define TWO void f(struct Plain*); void g(struct Plain*);\nstruct Plain {};\nnamespace T { void k(); }\nnamespace S { TWO }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T")), ("S", "g", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "E7d_macro_tail_into_kept",
        "#define HEAD void f(struct Fresh*); void\nnamespace T { void k(); }\nnamespace S { HEAD g(); }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &[(R("T"), "Fresh")],
    );
    review_probe(
        "E7e_kept_use_macro_KD1",
        "#define PL struct Plain\nstruct Plain;\nnamespace T { }\nnamespace N { void h(PL*); }\n",
        none,
        &[],
        &[("", "Plain", R("T"))],
        &[(R("N"), "Plain")],
    );
    review_probe(
        "E7e2_kept_use_fnlike_KD1",
        "#define ID(x) x\nstruct Plain;\nnamespace T { }\nnamespace N { void h(ID(struct Plain)*); }\n",
        none,
        &[],
        &[("", "Plain", R("T"))],
        &[(R("N"), "Plain")],
    );
    review_probe(
        "E7f_block_macro_unrelated",
        "#define CHECK(x) (void)sizeof(struct Other*)\nstruct Other {};\nnamespace S { void f() { CHECK(1); } }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Other"), (R(""), "Other")],
    );
    review_probe(
        "E7g_member_macro",
        "#define MEM struct Fresh* p;\nnamespace T { void k(); }\nnamespace S { struct f { MEM }; }\nnamespace T { }\n",
        none,
        &[],
        &fresh("S", "T"),
        &tf("T"),
    );
    review_probe(
        "E7h_nested_fnlike",
        "#define ID(x) x\n#define PTR(x) ID(x)*\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(PTR(struct Plain)); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "E7i_paste_token",
        "#define CAT(a, b) a##b\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { void f(struct CAT(Pl, ain)*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "E7j_macro_whole_decl_last",
        "#define DECL void f(struct Plain*);\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { DECL }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "E7k_kept_macro_two_decls_one_uses",
        "#define TWO struct Plain; void h(struct Plain*);\nnamespace T { }\nnamespace N { TWO }\n",
        none,
        &[],
        &[("N", "Plain", R("T"))],
        &[(R("N"), "Plain")],
    );
    // PP1 (attack 8).
    review_probe(
        "P8a_pragma_body",
        "namespace T { void k(); }\nnamespace S { void f() {\n#pragma GCC diagnostic push\n} }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8b_if_extent",
        "namespace T { void k(); }\nnamespace S { void f(\n#if 1\nint\n#endif\n); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8c_skipped_group",
        "namespace T { void k(); }\nnamespace S { void f(\n#if 0\n#error no\n#endif\nint); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8d_hash_in_literal_comment",
        "namespace T { void k(); }\nnamespace S { void f(const char* = \"#define X\"); /* \n#include <x> */ }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8g_partial_macro_start",
        "#define BEGIN_F void f(\nnamespace T { void k(); }\nstruct Plain {};\nnamespace S { BEGIN_F struct Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    let early = "#define BEGIN_F void f(\nstruct Plain {};\nnamespace T { void k(); }\n\
                 namespace S { BEGIN_F struct Plain*); }\nnamespace T {}";
    let unit = parse(early);
    assert_eq!(unit.decl_text(unit.decl("S", "f")), "BEGIN_F struct Plain*);");
    review_probe(
        "macro_start_with_early_tag",
        early,
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("T"), "f")],
    );
    review_probe(
        "P8h_partial_macro_cross",
        "#define CLOSE ); void g(\nnamespace T { void k(); }\nnamespace S { void f(int CLOSE int); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8i_digraph_directive",
        "namespace T { void k(); }\nnamespace S { void f(\n%:if 1\nint\n%:endif\n); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    review_probe(
        "P8j_null_directive",
        "namespace T { void k(); }\nnamespace S { void f(\n#\nint); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "f")],
    );
    // _Pragma push/pop_macro in a moved body changes kept text's macro state.
    review_probe(
        "P8e_pragma_op_pop_macro",
        "#define NM Q\n_Pragma(\"push_macro(\\\"NM\\\")\")\n#undef NM\n#define NM R\nnamespace T { void k(); }\nnamespace S { void f() { _Pragma(\"pop_macro(\\\"NM\\\")\") } }\nnamespace NM { struct X; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R(""), "Q"), (R(""), "R")],
    );
    review_probe(
        "P8e2_pragma_op_pop_macro_ns_scope",
        "#define NM Q\n_Pragma(\"push_macro(\\\"NM\\\")\")\n#undef NM\n#define NM R\nnamespace T { void k(); }\nnamespace S { void f(int = 0 _Pragma(\"pop_macro(\\\"NM\\\")\")); }\nnamespace NM { struct X; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R(""), "Q"), (R(""), "R")],
    );
}

#[test]
fn round_four_friends_two_dest() {
    use TagProbeScope::*;
    let none: &[(&str, &str)] = &[];
    review_probe(
        "F9a_hidden_friend_moved_into_kept_use",
        "namespace S { struct C { friend struct Plain; }; }\nnamespace T { void h(struct Plain*); }\n",
        none,
        &[],
        &[("S", "C", R("T"))],
        &[(R("T"), "Plain"), (R("S"), "Plain")],
    );
    review_probe(
        "F9b_use_redeclares_hidden_friend_moved",
        "namespace T { void k(); }\nnamespace S { struct C { friend struct Plain; }; void f(struct Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("S"), "Plain")],
    );
    review_probe(
        "F9c_paste_reveals_kept_friend",
        "namespace T { struct C { friend struct Plain; }; }\nnamespace S { void f(struct Plain*); }\n",
        none,
        &[],
        &[("S", "f", R("T")), ("S", "Plain", R("T"))],
        &[(R("T"), "Plain"), (R("S"), "Plain")],
    );
    review_probe(
        "F9d_friend_fn_param_moved_class",
        "namespace T { void k(); }\nnamespace S { struct C { friend void g(struct Fresh*); }; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "C", R("T")), ("S", "Fresh", R("T"))],
        &[(R("T"), "Fresh"), (R("S"), "Fresh")],
    );
    review_probe(
        "F9e_friend_first_then_kept_use_moved_tag",
        "namespace S { struct C { friend struct Plain; }; struct Plain; void h(struct Plain*); }\nnamespace W { }\n",
        none,
        &[],
        &[("S", "Plain", R("W"))],
        &[(R("S"), "Plain"), (R("W"), "Plain")],
    );
    // Two destinations.
    review_probe(
        "TD1_two_dest_nested",
        "namespace T { void k(); namespace W { void k2(); } }\nnamespace S { void f(struct Plain*); void g(struct Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "f", R("T")), ("S", "Plain", R("T")), ("S", "g", R("T::W"))],
        &[(R("T"), "Plain"), (R("T::W"), "Plain")],
    );
    review_probe(
        "TD2_two_dest_siblings_share_tag",
        "namespace T { void k(); }\nnamespace W { void k2(); }\nnamespace S { void f(struct Plain*); void g(struct Plain*); }\nnamespace T { }\nnamespace W { }\n",
        none,
        &[],
        &[("S", "f", R("T")), ("S", "Plain", R("T")), ("S", "g", R("W"))],
        &[(R("T"), "Plain"), (R("W"), "Plain")],
    );
    review_probe(
        "TD3_witness_moved_to_other_dest",
        "struct Plain;\nnamespace T { void k(); }\nnamespace W { }\nnamespace S { void f(struct Plain*); }\nnamespace T { }\n",
        none,
        &[],
        &[("", "Plain", R("W")), ("S", "f", R("T"))],
        &[(R("T"), "Plain"), (R("W"), "Plain"), (R(""), "Plain")],
    );
    // Multi-declarator.
    review_probe(
        "X1_multi_declarator",
        "namespace T { void k(); }\nnamespace S { struct Fresh *a, *b; }\nnamespace T { }\n",
        none,
        &[],
        &[("S", "b", R("T"))],
        &[(R("T"), "Fresh"), (R("S"), "Fresh"), (R("T"), "b")],
    );
}

#[test]
fn kept_found_tag_can_be_the_last_allocated_declaration() {
    let unit =
        parse("namespace T {} namespace S { struct Other; } struct Plain; void g(struct Plain*);");
    let (add, remove) = move_view(&unit, "S", "T", &["Other"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert!(unit.qc("", "Plain", &cf).ends_with(" own"));
}

#[test]
fn macro_expansion_of_pragma_is_a_preprocessing_site() {
    use TagProbeScope::R;
    review_probe(
        "P8e_pragma_op_pop_macro",
        "#define NM Q\n_Pragma(\"push_macro(\\\"NM\\\")\")\n#undef NM\n#define NM R\n\
         #define POP _Pragma(\"pop_macro(\\\"NM\\\")\")\n\
         namespace T {}\nnamespace S { void f() { POP } }\n\
         namespace NM { struct X; }\nnamespace T {}",
        &[],
        &[],
        &[("S", "f", R("T"))],
        &[(R(""), "Q"), (R(""), "R")],
    );
}

#[test]
fn prefix_continuation_has_no_plain_run_proof() {
    use kiln_parse::{ConstexprLimits, continue_preprocessed, parse_prefix};
    use kiln_pp::{MemoryResolver, PpOptions, Preprocessor};

    let header = "#pragma once\nint\n";
    let main = "void g(int);\nnamespace T { void k(); }\nnamespace S { void f(\n\
                #include \"arg.inc\"\n); }\nvoid g(\n#include \"arg.inc\"\n);\nnamespace T {}\n";
    let target = Target::for_arch(Arch::X86_64);
    let opts = ParseOptions { written_refs: true, decl_extents: true, ..Default::default() };
    let pp_opts = |header: bool| {
        let mut o = PpOptions::new(opts.std);
        o.parser_pragmas = true;
        o.main_is_header = header;
        o
    };
    let sm = SourceManager::new();
    let i = Arc::new(Interner::new());
    let sink = MemorySink::new();
    let diags = DiagEngine::new(&sm, &DiagOptions::default(), sink.clone());
    let ast = {
        let pfile = sm.add_virtual("prefix.h", "struct Unrelated;\n".to_owned()).unwrap();
        let mut pp = Preprocessor::new(&sm, &diags, &i, pp_opts(true));
        pp.enter_main_file(pfile);
        let prefix = parse_prefix(
            pp,
            Arc::clone(&i),
            &diags,
            target.clone(),
            &opts,
            ConstexprLimits::default(),
        );
        let file = sm.add_virtual("t.cpp", main.to_owned()).unwrap();
        let mut pp = Preprocessor::new(&sm, &diags, &i, pp_opts(false));
        pp.set_include_resolver(Box::new(MemoryResolver::new().with_header("arg.inc", header)));
        pp.enter_main_file(file);
        continue_preprocessed(prefix.sema, pp, &target, &opts).0.ast
    };
    let errors: Vec<_> = sink.take().into_iter().filter(|d| d.level == Level::Error).collect();
    assert!(errors.is_empty(), "{errors:?}");
    drop(diags);
    let continued = Unit { ast, i, sm, src: main.to_owned() };
    let fresh = parse_checked_with_headers(main, true, &[("arg.inc", header)]).unwrap();
    for (unit, carried) in [(&continued, true), (&fresh, false)] {
        let (add, remove) = move_view(unit, "S", "T", &["f"]);
        let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
        let expected = if carried {
            NsViewError::MacroStateUnknown
        } else {
            NsViewError::NotPlainText(add[0].1)
        };
        assert_eq!(unit.qe("", "g", &cf), expected);
    }
}

#[test]
fn snapshot_does_not_restore_plain_run_evidence() {
    let unit = parse("namespace T {} namespace S { void f(); }");
    let (add, remove) = move_view(&unit, "S", "T", &["f"]);
    let at = NsRef::Real(unit.ns("T"));
    let name = unit.id("f");
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    assert!(lookup_in_namespace(&unit.ast, at, name, &cf).is_ok());

    let mut ast: Ast = kiln_snap::from_bytes(&kiln_snap::to_bytes(&unit.ast)).unwrap();
    let mut writer = kiln_snap::Writer::new();
    unit.ast.put_written_refs(&mut writer);
    ast.get_written_refs(&mut kiln_snap::Reader::new(&writer.into_bytes()), (true, false), 0)
        .unwrap();
    assert!(lookup_in_namespace(&ast, at, name, &NsCounterfactual::NONE).is_ok());
    assert_eq!(lookup_in_namespace(&ast, at, name, &cf), Err(NsViewError::MacroStateUnknown));
}

#[test]
fn round_four_repeated_kept_tag_query() {
    let unit = parse("struct Plain; namespace T {} namespace N { void h(struct Plain*); }");
    let (add, remove) = move_view(&unit, "", "T", &["Plain"]);
    let cf = NsCounterfactual { add: &add, remove: &remove, ..Default::default() };
    let n = NsRef::Real(unit.ns("N"));
    let t = NsRef::Real(unit.ns("T"));
    let name = unit.id("Plain");
    let refusal = lookup_in_namespace(&unit.ast, n, name, &cf).unwrap_err();
    assert!(matches!(refusal, NsViewError::Unanswerable(_)));
    assert!(lookup_in_namespace(&unit.ast, t, unit.id("h"), &cf).is_ok());
    assert_eq!(lookup_in_namespace(&unit.ast, n, name, &cf), Err(refusal));
    assert!(lookup_in_namespace(&unit.ast, n, name, &NsCounterfactual::NONE).is_ok());
    assert_eq!(lookup_in_namespace(&unit.ast, n, name, &cf), Err(refusal));
}
