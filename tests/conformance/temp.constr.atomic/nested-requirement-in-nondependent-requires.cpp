// A nested requirement inside a requires-expression that is itself an operand
// of a nested requirement: what it needs is instantiated, whether the inner
// requires-expression is a constraint, an operand, or in the body of a lambda
// ([expr.prim.req.nested]/2, [expr.prim.req.general]/5) (WP-5599).
//@ std: c++20
//@ expect: compile-fail
//@ diag: 10:54 error "static assertion failed due to requirement '1 < 0'"
//@ diag: 10:54 error "static assertion failed due to requirement '2 < 0'"
//@ diag: 10:54 error "static assertion failed due to requirement '3 < 0'"
template <int N> constexpr int bad() { static_assert(N < 0); return 1; }
template <class T> concept Constraint = requires(T t) { t; requires requires { requires (bad<1>() == 1); }; };
static_assert(Constraint<int>);
template <class T> concept Operand =
    requires(T t) { t; requires (requires { requires (bad<2>() == 1); } && sizeof(T) > 0); };
static_assert(Operand<int>);
template <class T> concept Lambda =
    requires(T t) { t; requires [] { return requires { requires (bad<3>() == 1); }; }(); };
static_assert(Lambda<int>);
