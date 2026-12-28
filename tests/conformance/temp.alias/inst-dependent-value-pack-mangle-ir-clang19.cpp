// The Itanium C++ ABI mangles an alias as the type it names. At clang compat
// 19 the value of an alias argument is substituted, also over an unexpanded
// pack when every part of the expression is evaluated there: `sizeof`,
// `alignof`, `noexcept`, casts, braced initializers, operators, literals,
// expression traits and calls of a plain function. The parameters are then
// plain `long`, as clang 19 has them. A type trait has no value before the
// expansion and keeps its expression (WP-5845).
//@ expect: ir
//@ requires: clang<22
//@ std: c++17
template <class...> using V = void;
template <class U, class...> using F = U;
namespace ns { template <class...> using V = void; }
struct A { int x; };
char by_type(int);
int by_type(...);
constexpr bool id(bool b) { return b; }
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;

template <class... T> void f_sizeof(Ct<sizeof(V<decltype(T::x)> *) != 0, long, char>...) {}
template <class... T> void f_sizeof_expr(Ct<sizeof((F<int, decltype(T::x)>)0) == 4, long, char>...) {}
template <class... T> void f_alignof(Ct<alignof(F<int, decltype(T::x)>) == 4, long, char>...) {}
template <class... T> void f_noexcept(Ct<noexcept((F<int, decltype(T::x)>)0), long, char>...) {}
template <class... T> void f_c_cast(Ct<(F<bool, decltype(T::x)>)1, long, char>...) {}
template <class... T> void f_static_cast(Ct<static_cast<F<bool, decltype(T::x)>>(1), long, char>...) {}
template <class... T> void f_functional(Ct<bool(sizeof(V<decltype(T::x)> *)), long, char>...) {}
template <class... T> void f_unary(Ct<!(sizeof(V<decltype(T::x)> *) == 0), long, char>...) {}
template <class... T> void f_cond(Ct<(sizeof(V<decltype(T::x)> *) != 0 ? true : false), long, char>...) {}
template <class... T> void f_char(Ct<sizeof(V<decltype(T::x)> *) != '\0', long, char>...) {}
template <class... T> void f_braced(Ct<F<bool, decltype(T::x)>{true}, long, char>...) {}
template <class... T> void f_expr_trait(Ct<__is_rvalue_expr((F<int, decltype(T::x)>)0), long, char>...) {}
template <class... T> void f_call_size(Ct<sizeof(by_type((F<int, decltype(T::x)>)0)) == 1, long, char>...) {}
template <class... T> void f_call(Ct<id(sizeof(V<decltype(T::x)> *) != 0), long, char>...) {}
template <class... T> void f_builtin(Ct<__builtin_constant_p((F<int, decltype(T::x)>)0), long, char>...) {}
template <class... T> void f_array(Ct<sizeof(F<char[8], decltype(T::x)>) == 8, long, char>...) {}
template <class... T> void f_qualified(Ct<sizeof(ns::V<decltype(T::x)> *) == 8, long, char>...) {}
template <class... T> void f_lref(Ct<sizeof(F<int, decltype(T::x)> &) == 4, long, char>...) {}
template <class... T> void f_rref(Ct<sizeof(F<int, decltype(T::x)> &&) == 4, long, char>...) {}
int main() {
  f_array<A>(1);
  f_qualified<A>(1);
  f_lref<A>(1);
  f_rref<A>(1);
  f_braced<A>(1);
  f_expr_trait<A>(1);
  f_call_size<A>(1);
  f_call<A>(1);
  f_builtin<A>(1);
  f_sizeof<A>(1);
  f_sizeof_expr<A>(1);
  f_alignof<A>(1);
  f_noexcept<A>(1);
  f_c_cast<A>(1);
  f_static_cast<A>(1);
  f_functional<A>(1);
  f_unary<A>(1);
  f_cond<A>(1);
  f_char<A>(1);
}
