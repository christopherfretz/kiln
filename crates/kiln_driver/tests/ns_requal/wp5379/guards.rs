//! WP-5379. Isolate lookup, parameter and enclosing-body checks for D1 and D3.
use super::{CHECK, ORDINARY, Want, check, program, refuses};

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
    refuses(CHECK, "(check)((expr), #expr)");
    refuses(
        "struct H { static int check(int,const char*); };",
        "H::check((expr), #expr)",
    );
    refuses(
        "extern \"C\" unsigned long strlen(const char*);",
        "((expr) + int(strlen(#expr)))",
    );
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
    refuses(
        "struct Message { Message(int, ...); };",
        "(Message(0, #expr), (expr))",
    );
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
    refuses(
        "struct X {}; int operator+(X,const char*);",
        "((expr) + ::operator+(X{}, #expr))",
    );
}

#[test]
fn d1_every_redeclaration_must_be_attribute_free() {
    let site = "int run() { return EXPECT(detail::f(S{})); }
         int check(const char*) __attribute__((nonnull(1)));";
    check(
        &program("int check(const char*);", "(check(#expr), (expr))", site),
        Want::Refuse,
    );
}

#[test]
fn d3_a_local_class_is_not_an_ordinary_owner() {
    let site = "int run() {
        struct Message { Message(const char*); };
        return EXPECT(detail::f(S{}));
    }";
    check(&program("", "(Message(#expr), (expr))", site), Want::Refuse);
}
