// A type trait over an unexpanded pack has no value yet (spec/ast.md
// §18.14, spec/sema-templates.md §4.10, WP-5845). At clang compat 19 its
// converted form is a placeholder, `false`: no `alias:` key may name it,
// also where another argument is dependent and would make the use keyable
// (`Ct<..., U, char>`). Every element is `true`, so the only keys of `Ct`
// for a list of types are those with `true`. The same holds for a trait
// below a call, a braced initializer or an expression trait: `below` is not
// instantiated, so nothing may form `Ct<true, short, ...>`; the values in
// `beside`, without a trait, do form `Ct<true, long long, ...>`.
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
template <class... T> void below(
    Ct<sizeof(by_type(__is_same(V<decltype(T::x)>, void))) == 1, short, char[2]> &...,
    Ct<F<bool, decltype(T::x)>{__is_same(V<decltype(T::x)>, void) || true}, short, char[3]> &...,
    Ct<__is_rvalue_expr((F<int, decltype(T::x)>)__is_same(V<decltype(T::x)>, void)), short, char[4]> &...);
template <class... T> void beside(
    Ct<sizeof(by_type((F<int, decltype(T::x)>)0)) == 1, long long, char[2]> &...,
    Ct<F<bool, decltype(T::x)>{true}, long long, char[3]> &...,
    Ct<__is_rvalue_expr((F<int, decltype(T::x)>)0), long long, char[4]> &...);
int a = param<A>(1);
L<long, long> b = O<A, A>::nested<long, long>();
int c = fold<A, A>();
