//! First end-to-end checks of the Oven through the test DSL.

mod common;
use common::*;

/// [expr.const]/5: a constant expression evaluates arithmetic.
#[test]
fn expr_const_arith() {
    ok("static_assert(1 + 2 == 3);");
}

/// [dcl.constexpr]/3: a constexpr function may recurse.
#[test]
fn dcl_constexpr_recursion() {
    ok("constexpr int fib(int n) { return n < 2 ? n : fib(n - 1) + fib(n - 2); }
        static_assert(fib(10) == 55);");
}

/// [dcl.constexpr] Only the qualified array is spelled. The bridge must
/// supply the type of the stored image even on the first evaluation.
#[test]
fn frozen_string_has_an_unqualified_array_type() {
    let tu = ok(r#"constexpr char str[] = "hey";"#);
    let image = tu.ast.consts.aggregate(tu.value("str")).unwrap();
    let ty = &tu.ast.types;
    assert_eq!(ty.array_size(image.ty), Some(4));
    assert_eq!(ty.element(image.ty), Some(kiln_ast::QualType::CHAR));
}
