// A type trait over an unexpanded pack has no value yet (spec/ast.md
// §18.14, spec/sema-templates.md §4.10, WP-5845). At clang compat 19 its
// converted form is a placeholder, `false`: no `alias:` key may name it,
// also where another argument is dependent and would make the use keyable
// (`Ct<..., U, char>`). Every element is `true`, so the only keys of `Ct`
// for a list of types are those with `true`. The same holds for a trait
// below a call, a braced initializer, an expression trait or an array
// bound, and for a call of a template specialization: `below` is not
// instantiated, so nothing may form a `Ct` with `short`; the values in
// `beside`, without a trait, do form `Ct<true, long long, ...>`. A
// function whose template argument is such a trait, as in `N::named`, stays
// as written too, also below another function (`inner`), a qualifier
// (`qualifier`) or a type (`type`): there is no `Ct` with `char[7]` to
// `char[10]`.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: alias-inst-dependent-value-pack-compat19.refs
template <class...> using V = void;
struct A { int x; };
template <bool, class X, class Y> struct C { using type = Y; };
template <class X, class Y> struct C<true, X, Y> { using type = X; };
template <bool B, class X, class Y> using Ct = typename C<B, X, Y>::type;
template <class...> struct L {};
template <class... T> int param(Ct<__is_same(V<decltype(T::x)>, void), long, char>... v) { return (sizeof(v) + ...); }
template <class... T> struct O {
  template <class... U> static L<Ct<__is_same(V<decltype(T::x)>, void), U, char>...> nested();
};
template <class... T> int fold() { return (sizeof(Ct<__is_same(V<decltype(T::x)>, void), long, char>) + ...); }
template <class U, class...> using F = U;
char by_type(int);
int by_type(...);
template <class W> constexpr bool deduced(W w) { return w; }
template <class... T> void below(
    Ct<sizeof(by_type(__is_same(V<decltype(T::x)>, void))) == 1, short, char[2]> &...,
    Ct<F<bool, decltype(T::x)>{__is_same(V<decltype(T::x)>, void) || true}, short, char[3]> &...,
    Ct<__is_rvalue_expr((F<int, decltype(T::x)>)__is_same(V<decltype(T::x)>, void)), short, char[4]> &...,
    Ct<sizeof(char[__is_same(V<decltype(T::x)>, void) + 1]) == 1, short, char[5]> &...,
    Ct<deduced(sizeof(V<decltype(T::x)> *) != 0), short, char[6]> &...);
template <class... T> void beside(
    Ct<sizeof(by_type((F<int, decltype(T::x)>)0)) == 1, long long, char[2]> &...,
    Ct<F<bool, decltype(T::x)>{true}, long long, char[3]> &...,
    Ct<__is_rvalue_expr((F<int, decltype(T::x)>)0), long long, char[4]> &...,
    Ct<sizeof(char[sizeof(V<decltype(T::x)> *)]) == 8, long long, char[5]> &...);
template <bool B> int nx() noexcept(B);
template <class T> struct W { static void s() noexcept; };
template <class... T> struct N {
  template <class... U> static L<Ct<noexcept(nx<__is_same(V<decltype(T::x)>, void)>()), U, char[7]>...> named();
  template <class... U> static L<Ct<noexcept(nx<noexcept(nx<__is_same(V<decltype(T::x)>, void)>())>()), U, char[8]>...> inner();
  template <class... U> static L<Ct<noexcept(W<char[noexcept(nx<__is_same(V<decltype(T::x)>, void)>()) + 1]>::s()), U, char[9]>...> qualifier();
  template <class... U> static L<Ct<sizeof(char[noexcept(nx<__is_same(V<decltype(T::x)>, void)>()) + 1]) == 2, U, char[10]>...> type();
};
int a = param<A>(1);
L<long, long> b = O<A, A>::nested<long, long>();
int c = fold<A, A>();
using D = decltype(N<A, A>::named<long, long>());
using E = decltype(N<A, A>::inner<long, long>());
using F9 = decltype(N<A, A>::qualifier<long, long>());
using G = decltype(N<A, A>::type<long, long>());
