// [expr.const], [basic.compound]: a class that points to an array of a class
// holding it by value: the evaluator's type table has the complete size of
// both, whichever is met first, behind a pointer or not (WP-5906).
//@ std: c++20
//@ expect: compile-ok
struct S; struct X;
constexpr S *ps = nullptr;
constexpr X *px = nullptr;
static_assert(!ps && !px);
struct S { const X *x = nullptr; X (*y)[2] = nullptr; mutable int m = 0; };
struct X { S s; int v = 7; };
constexpr X x[2] = {{}, {{}, 9}};
constexpr S t{&x[0]};
static_assert(t.x[1].v == 9 && t.x + 1 == &x[1]);
static_assert(sizeof(X) == 32 && sizeof(X[2]) == 64);
