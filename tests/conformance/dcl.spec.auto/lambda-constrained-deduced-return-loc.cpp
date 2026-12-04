// [dcl.type.auto.deduct]/2, [expr.prim.lambda.closure] (WP-4234c):
// A lambda with a constrained deduced trailing return type (`-> Small auto`,
// `-> Small decltype(auto)`, `-> SmallN<4> auto`) reports "deduced type ...
// does not satisfy ..." at the type-constraint (not at the lambda introducer
// `[`), both for non-generic / generic lambdas and for lambdas instantiated
// inside function templates.
//@ expect: compile-fail
//@ std: c++23
//@ strict-diags
//@ diag: 31:19 error "deduced type 'long' does not satisfy 'Small'"
//@ diag: 26:36 note "because 'sizeof(long) <= 4' (8 <= 4) evaluated to false"
//@ diag: 33:25 error "deduced type 'long' does not satisfy 'Small'"
//@ diag: 34:12 note "::operator()<long>' requested here"
//@ diag: 26:36 note "because 'sizeof(long) <= 4' (8 <= 4) evaluated to false"
//@ diag: 36:25 error "deduced type 'long' does not satisfy 'Small'"
//@ diag: 37:12 note "::operator()<long>' requested here"
//@ diag: 26:36 note "because 'sizeof(long) <= 4' (8 <= 4) evaluated to false"
//@ diag: 39:25 error "deduced type 'long' does not satisfy 'SmallN<4>'"
//@ diag: 40:12 note "::operator()<long>' requested here"
//@ diag: 27:44 note "because 'sizeof(long) <= 4' (8 <= 4) evaluated to false"
//@ diag: 28:53 error "deduced type 'double' does not satisfy 'Small'"
//@ diag: 28:91 note "::operator()<double>' requested here"
//@ diag: 29:9 note "in instantiation of function template specialization 't<int>' requested here"
//@ diag: 26:36 note "because 'sizeof(double) <= 4' (8 <= 4) evaluated to false"

template <class T> concept Small = sizeof(T) <= 4;
template <class T, int N> concept SmallN = sizeof(T) <= N;
template <class T> int t() { auto l = [](auto x) -> Small auto { return x; }; return (int)l(1.0); }
int a = t<int>();

auto l1 = []() -> Small auto { return 1L; };

auto l2 = [](auto x) -> Small auto { return x; };
long b = l2(1L);

auto l3 = [](auto x) -> Small decltype(auto) { return x; };
long c = l3(1L);

auto l4 = [](auto x) -> SmallN<4> auto { return x; };
long d = l4(1L);

// Valid satisfied twins.
auto ok1 = []() -> Small auto { return 1; };
int ok2 = l2(1);
int ok3 = l3(1);
int ok4 = l4(1);
