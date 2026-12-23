//! WP-5379. Isolate lookup, parameter and enclosing-body checks for D1 and D3.
use super::{CHECK, ORDINARY, RUN, STR, Want, check, program, refuses};

#[test]
fn d1_argument_dependent_lookup_is_open_even_without_a_competitor() {
    for (ty, value) in [
        ("Tag", "Tag{}"),
        ("Tag*", "(Tag*)nullptr"),
        ("Kind", "k"),
        ("int", "k"),
        ("int", "ToInt{}"),
    ] {
        let defs = format!(
            "struct Tag {{}}; enum Kind {{ k }}; struct ToInt {{ operator int(); }};
             int check({ty}, const char*);"
        );
        refuses(&defs, &format!("((expr) + check({value}, #expr))"));
    }
}

// [namespace.udecl]. The reference records the shadow as found_decl.
// This local veto also has a backstop in the TU-wide scan, since a
// found using-shadow necessarily exists in the declaration table.
#[test]
fn d1_single_using_still_is_not_a_direct_function_name() {
    refuses(
        "namespace sink { int check(const char*); } using sink::check;",
        "(check(#expr), (expr))",
    );
}

#[test]
fn d1_nonordinary_literal_and_indirect_callee() {
    refuses("int check(const void*);", "(check(L\"x\" #expr), (expr))");
    // [expr.call]. A builtin call has a BuiltinFnToFnPtr conversion,
    // so the ordinary callee-decay check fires before the builtin-id
    // backstop. Even a direct declaration carries the builtin attribute.
    refuses("", "((expr) + __builtin_strlen(#expr))");
    refuses(CHECK, "(check)((expr), #expr)");
    // WP-5543: a qualified call to a static member function taking `const char*`
    // (`H::check((expr), #expr)`) now proves decay; a non-static member call or
    // static call via a function pointer still refuses.
    refuses(
        "struct H { static int check(int,const char*); }; using Fn = int(*)(int,const char*); static Fn fp = &H::check;",
        "fp((expr), #expr)",
    );
    refuses("extern \"C\" unsigned long strlen(const char*);", "((expr) + int(strlen(#expr)))");
}

#[test]
fn d1_body_must_have_a_runtime_nontemplate_owner() {
    for context in [
        "template<class T> int run() { return EXPECT(detail::f(S{})); }",
        "template<class T> struct R { int run() { return EXPECT(detail::f(S{})); } };",
        "int run() { struct Local { int value() { return EXPECT(detail::f(S{})); } }; return Local{}.value(); }",
        "auto run = [] { static int seen; ++seen; return EXPECT(detail::f(S{})); };",
        "int run() { if constexpr (false) return EXPECT(detail::f(S{})); return 0; }",
    ] {
        check(&program(CHECK, ORDINARY, context), Want::Refuse);
    }
}

#[test]
fn d3_requires_an_ordinary_class_and_a_fixed_char_pointer_parameter() {
    refuses(
        "struct Base { Base(const char*); }; struct Message : Base { using Base::Base; };",
        "(Message(#expr), (expr))",
    );
    refuses("struct Message { Message(int, ...); };", "(Message(0, #expr), (expr))");
    refuses(
        "struct Message { Message(int, const volatile char*); };",
        "(Message(0, #expr), (expr))",
    );
    refuses(
        "template<class T> struct Outer { struct Message { Message(const char*); }; };",
        "(Outer<int>::Message(#expr), (expr))",
    );
}

#[test]
fn d1_an_explicit_operator_call_is_not_an_ordinary_name() {
    refuses("struct X {}; int operator+(X,const char*);", "((expr) + ::operator+(X{}, #expr))");
}

#[test]
fn d1_every_redeclaration_must_be_attribute_free() {
    let site = "int run() { return EXPECT(detail::f(S{})); }
         int check(const char*) __attribute__((nonnull(1)));";
    check(&program("int check(const char*);", "(check(#expr), (expr))", site), Want::Refuse);
}

#[test]
fn d3_a_local_class_is_not_an_ordinary_owner() {
    let site = "int run() {
        struct Message { Message(const char*); };
        return EXPECT(detail::f(S{}));
    }";
    check(&program("", "(Message(#expr), (expr))", site), Want::Refuse);
}

// [expr.sizeof]. A generic refusal loses the evidence that the bound
// itself is observed, including after a second macro expansion.
#[test]
fn sizeof_reports_the_observed_array_bound() {
    for body in ["((expr) + sizeof(#expr))", "((expr) + sizeof(XSTR(expr)))"] {
        check(&program(STR, body, RUN), Want::LengthObserved);
    }
}

// [dcl.init.ref], [temp.deduct.call]. The bound is part of the type
// bound directly to the parameter, whether fixed or deduced.
#[test]
fn array_reference_binding_reports_the_observed_array_bound() {
    for decl in
        ["int take(const char (&)[15]);", "template<unsigned long N> int take(const char (&)[N]);"]
    {
        check(&program(decl, "((expr) + take(#expr))", RUN), Want::LengthObserved);
    }
}

// Unlike strlen, memcmp has a recognized library twin without an
// implicit nothrow or pure attribute. Its declaration otherwise fits D1.
#[test]
fn d1_rejects_an_attribute_free_library_builtin() {
    let decl = r#"extern "C" int memcmp(const void*, const void*, __SIZE_TYPE__);"#;
    check(&program(decl, r#"((expr) + memcmp(#expr, "x", 1))"#, RUN), Want::Unknown);
}

// [namespace.udecl], [temp.res]. A qualified call avoids ADL and has
// neither a found shadow nor explicit template arguments. Only the
// translation-unit scan sees each unrelated same-name declaration.
fn qualified_sink_with(extra: &str) {
    let decls = format!("namespace sink {{ int check(const char*); }} {extra}");
    check(&program(&decls, "(sink::check(#expr), (expr))", RUN), Want::Unknown);
}

#[test]
fn d1_qualified_target_with_an_unused_using_shadow_refuses() {
    qualified_sink_with("namespace other { using sink::check; }");
}

#[test]
fn d1_qualified_target_with_a_same_name_member_template_refuses() {
    // An actual template call also fails the selected function's
    // template check (and the explicit-argument check for check<T>).
    // The unrelated template here leaves only the name scan active.
    qualified_sink_with("struct Other { template<class T> int check(T); };");
}

#[test]
fn d1_qualified_target_with_an_unresolved_using_declaration_refuses() {
    qualified_sink_with("template<class T> struct Other : T { using T::check; };");
}

// [expr.type.conv], [dcl.init.list]. Message{...} builds a temporary
// object. Message({...}) has a braced argument. Neither takes the
// single non-braced expression path that wraps a constructor in a
// functional cast, where checking the list flags is defensive.
#[test]
fn d3_a_braced_temporary_or_argument_is_not_an_ordinary_cast() {
    let decl = "struct Message { Message(const char*); };";
    for body in ["(Message{#expr}, (expr))", "(Message({#expr}), (expr))"] {
        check(&program(decl, body, RUN), Want::Unknown);
    }
}

// A block-scope extern declaration has a Function DeclContext, not a TU or
// namespace context, so `ordinary_context(callee)` refuses even when it is
// the sole declaration of `check` in the translation unit.
#[test]
fn d1_block_scope_callee_declaration_refuses() {
    let site = "int run() { int check(int v, const char*); return EXPECT(detail::f(S{})); }";
    check(&program("", ORDINARY, site), Want::Unknown);
}

// An inheriting constructor `using Base::Base;` introduces a
// `ConstructorUsingShadow` alongside `Message(const char*)` that can compete
// at the edited array bound.
#[test]
fn d3_inheriting_constructor_shadow_alongside_own_ctor_refuses() {
    let decl =
        "struct Base { template<unsigned long N> requires (N == 21) Base(const char(&)[N]); };
struct Message : Base { using Base::Base; Message(const char*); };";
    check(&program(decl, "(Message(#expr), (expr))", RUN), Want::Unknown);
}

// Discarded or unknown attributes parsed on a leading `extern "C"`, free
// decl-specifier, trailing free declarator, member decl-specifier (`[[...]]`),
// or trailing member declarator must set `other_written_attrs` (bit 27) and
// refuse certification at both compat levels.
#[test]
fn d1_d3_parser_discarded_other_attrs_refuse() {
    for (decl, body) in [
        (
            r#"__attribute__((no_such_attr)) extern "C" int check(int v, const char*);"#,
            "check((expr), #expr)",
        ),
        ("int check(int v, const char*) __attribute__((no_such_attr));", "check((expr), #expr)"),
        ("struct M { M(const char*) __attribute__((no_such_attr)); };", "(M(#expr), (expr))"),
        ("__attribute__((no_such_attr)) int check(int v, const char*);", "check((expr), #expr)"),
        ("struct M { [[vendor::thing]] M(const char*); };", "(M(#expr), (expr))"),
    ] {
        check(&program(decl, body, RUN), Want::Unknown);
    }
}

// A `clang_builtin_alias` outer call is not an ordinary function edge on the
// path to a nested stringized argument. Pin with an explicit aarch64+sve target
// so the alias attribute attaches portably on any host architecture.
#[test]
fn d1_builtin_alias_outer_call_refuses() {
    use crate::wp5379::CALL;
    use crate::{RefRole, RequalSession, Scratch, ns, options, run_front_end};
    use kiln_driver::{StringizedKind, stringized_argument_certificate};

    let decl = format!(
        "{CHECK}\n__SVInt32_t wrap_dup(int) __attribute__((clang_builtin_alias(__builtin_sve_svdup_n_s32)));"
    );
    let src = program(&decl, "(wrap_dup(check((expr), #expr)), (expr))", RUN);
    let dir = Scratch::new();
    let path = dir.write("probe.cpp", &src);
    for compat in [19, 22] {
        let args = [
            "-std=c++20".to_owned(),
            "-fsyntax-only".to_owned(),
            "--target=aarch64-linux-gnu".to_owned(),
            "-march=armv8-a+sve".to_owned(),
            format!("-fclang-compat={compat}"),
            path.to_str().unwrap().to_owned(),
        ];
        let report = run_front_end("kiln++", &args, options(), |fe| {
            let opening = ns(fe.ast, &["legacy"]);
            let acme = fe.ast.symbols().intern("acme");
            let session = RequalSession::with_retained_openings(
                fe.ast,
                fe.sm,
                fe.pp.record().unwrap(),
                &[opening],
                acme,
                &[],
            )
            .unwrap();
            let offset = src.find(CALL).unwrap() + "EXPECT(detail::".len();
            let at = Some((fe.main_file.unwrap(), u32::try_from(offset).unwrap()));
            let row = fe
                .ast
                .written_refs
                .iter()
                .find_map(|(id, r)| {
                    (r.role == RefRole::Expr
                        && !r.range.lo.is_file()
                        && fe.sm.offset_of(fe.sm.spelling_loc(r.range.lo)) == at)
                        .then_some(id)
                })
                .unwrap();
            let target = session.projected_ref_owner(row).unwrap();
            let detail = stringized_argument_certificate(&session, row, 1, target, false).unwrap();
            let kinds: Vec<_> = detail.landings.iter().filter_map(|l| l.stringized_kind).collect();
            assert_eq!(kinds, vec![StringizedKind::Unknown], "compat {compat}: {detail:?}");
        })
        .unwrap();
        assert_eq!(report.errors, 0, "{:?}\n{src}", report.first_error);
    }
}
