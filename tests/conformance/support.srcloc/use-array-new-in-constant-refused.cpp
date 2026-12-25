// [expr.new]/23, [temp.deduct.general]/7, spec/ast.md §5.8 "Position"
// (WP-6073): a constant expression in a default argument needs elements
// that the list of another initializer leaves out at this place. Where the
// class has no default constructor it is not constant. An error in the
// default member initializer of the class itself is outside the immediate
// context, so it is an error also in a requires-expression, as for an
// array with a constant bound and for an object that is no array element.
// GCC 16.1 says false in all three forms; clang 22 and 19 crash on the
// first and give this error in the other two (docs/status/deviations.md).
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang crashes here
//@ diag: 18:43 error "type 'int' cannot be used prior to '::' because it has no members"
//@ diag: 18:43 error "type 'long' cannot be used prior to '::' because it has no members"
//@ diag: 18:43 error "type 'char' cannot be used prior to '::' because it has no members"
//@ diag: 1510:28 error "non-type template argument is not a constant expression"
constexpr int line(int l = __builtin_LINE()) { return l; }
template <class T> struct Invalid { T v = T::nothing; };
struct No { int v; constexpr No(int a) : v(a) {} };
template <class C> struct Uses {
  C *p = new C[line() < 1000 ? 2 : 4]{{1}, {2}};
  constexpr int get(int i) { int r = p[i].v; delete[] p; return r; }
};
template <class C> struct Four {
  C *p = new C[4]{{1}, {2}};
  constexpr int get(int i) { int r = p[i].v; delete[] p; return r; }
};
template <int I> struct Value { static constexpr int v = I; };
#line 1500
template <class C> int source_location(int a = requires { typename Value<Uses<C>{}.get(3)>; }) {
  return a;
}
template <class C> int constant(int a = requires { typename Value<Four<C>{}.get(3)>; }) {
  return a;
}
template <class C> int object(int a = requires { typename Value<C{}.v>; }) { return a; }
int r = source_location<Invalid<int>>();
int s = constant<Invalid<long>>();
int t = object<Invalid<char>>();
int argument(int a = Value<Uses<No>{}.get(3)>::v) { return a; }
