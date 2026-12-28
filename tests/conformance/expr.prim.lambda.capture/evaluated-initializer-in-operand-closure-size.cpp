// [intro.execution]/3, /5, [basic.def.odr]/2, [expr.prim.lambda.capture]/7: the
// initializer of a variable declared in an unevaluated operand is a
// full-expression, not a subexpression of the operand, so it is evaluated: it
// odr-uses the local variable it names, and the enclosing lambda captures it.
// An assignment, or an init-capture substituted as a part of the operand, does
// not. clang 22 and 19 agree on every size here (WP-5599).
//@ expect: compile-ok
//@ std: c++20
//@ skip(gcc): GCC does not evaluate the initializer
//@ args: -Wno-gnu-statement-expression
int function() {
    int x = 1;
    auto l1 = [=] { return sizeof(({ int n = x; n; })); };
    static_assert(sizeof(l1) == sizeof(int));
    auto l2 = [=] { return sizeof(({ auto q = [n = x] { return n; }; q(); })); };
    static_assert(sizeof(l2) == sizeof(int));
    auto l3 = [=] { return sizeof(({ int n = 0; n = x; n; })); };
    static_assert(sizeof(l3) == 1);
    auto l4 = [=] { return sizeof(({ int g(int y = sizeof(x)); 0; })); };
    static_assert(sizeof(l4) == 1);
    return l1() + l2() + l3() + l4();
}

template<class T> int in_template() {
    int x = 1;
    T y = 1;
    auto l1 = [=] { return sizeof(({ int n = x; n; })); };
    static_assert(sizeof(l1) == sizeof(int));
    auto l2 = [=] { return sizeof(({ T n = y; n; })); };
    static_assert(sizeof(l2) == sizeof(int));
    auto l3 = [=](auto z) { return sizeof(({ int n = x; n; })) + sizeof(z); };
    static_assert(sizeof(l3) == sizeof(int));
    auto l4 = [=] { return sizeof([n = y] { return n; }()); };
    static_assert(sizeof(l4) == 1);
    auto l5 = [=] { return sizeof(({ [n = x] { return n; }(); })); };
    static_assert(sizeof(l5) == 1);
    return l1() + l2() + l3(1) + l4() + l5();
}
int r = in_template<int>();
