// Several resolutions of one operator name at one place, a macro argument
// used as the operator more than once: each row holds the candidates of its
// own operands, also where one operand is an overloaded name, whose
// expression the resolution replaces (WP-5763, spec/ast.md §18.13.11).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: call-candidates-one-place.refs
namespace n {
struct A {
  int v;
};
struct S {
  S(int (*)(int));
};
A operator-(A);
A operator-(A, A);
A operator-(S, A);
} // namespace n
namespace m {
struct B {
  int v;
};
n::A operator-(B);
n::A operator-(n::A, B);
} // namespace m
int f(int);
int f(long);
n::A a;
m::B b;

// m's two, then all five, then n's three.
#define THREE(op, x, y) (op y, x op y, op x)
auto three = THREE(-, a, b);

// n's three, then the ones of the unary operand.
#define NAME_FIRST(op, g, y, x) (g op y, op x)
auto same = NAME_FIRST(-, f, a, a);
auto other = NAME_FIRST(-, f, a, b);
// The unary one first.
#define NAME_LAST(op, g, y, x) (op x, g op y)
auto last = NAME_LAST(-, f, a, b);

template <class T> auto binary(T y) { return NAME_FIRST(-, f, y, b); }
template <class T> auto unary(T x) { return NAME_FIRST(-, f, a, x); }
auto in_binary = binary(a);
auto in_unary = unary(b);
