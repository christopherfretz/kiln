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
    refuses("struct H { static int check(int,const char*); };", "H::check((expr), #expr)");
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
