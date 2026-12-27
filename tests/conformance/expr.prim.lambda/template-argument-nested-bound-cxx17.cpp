// [expr.prim.lambda]/2 (C++17): a lambda-expression is not allowed in a
// template-argument; an array bound inside one is a constant-expression of
// its own, where clang allows it (WP-5599).
//@ expect: compile-ok
//@ std: c++17
template <int N> struct X {};
X<((int (*)[([] { return 1; }())])nullptr) == nullptr> x;
