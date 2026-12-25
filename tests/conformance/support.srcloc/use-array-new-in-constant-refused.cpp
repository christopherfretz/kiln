// [expr.new]/23, [temp.deduct.general]/7, spec/ast.md §5.8 "Position"
// (WP-6073): a constant expression in a default argument needs elements
// that the list of another initializer leaves out at this place. Where the
// class has no default constructor it is not constant. An error in the
// default member initializer of the class is not in the immediate context,
// so it is one also in a requires-expression.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 14:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 1504:28 error "non-type template argument is not a constant expression"
constexpr int line(int l = __builtin_LINE()) { return l; }
struct No { int v; constexpr No(int a) : v(a) {} };
template <class T> struct Invalid { T v = T::nothing; };
template <class C> struct Uses {
  C *p = new C[line() < 1000 ? 2 : 4]{{1}, {2}};
  constexpr int get(int i) { int r = p[i].v; delete[] p; return r; }
};
template <int I> struct Value { static constexpr int v = I; };
#line 1500
template <class C> int requirement(int a = requires { typename Value<Uses<C>{}.get(3)>; }) {
  return a;
}
int r = requirement<Invalid<int>>();
int argument(int a = Value<Uses<No>{}.get(3)>::v) { return a; }
