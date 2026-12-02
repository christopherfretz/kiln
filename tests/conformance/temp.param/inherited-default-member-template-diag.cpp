// [temp.param]/12: a member template's default template argument written
// on its in-class declaration and inherited by its out-of-line
// definition is diagnosed at the occurrence after the `=` that wrote it,
// as clang 19 and 22 do: for a member template of a class template
// specialization, of a nested member template and of a member of a
// partial specialization (WP-3919).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:44 error "no type named 'Y' in 'Clk'"
//@ diag: 24:9 note "in instantiation of default argument for"
//@ diag: 18:74 error "no type named 'Y' in 'Clk'"
//@ diag: 25:17 note "in instantiation of default argument for"
//@ diag: 22:77 error "no type named 'Y' in 'Clk'"
//@ diag: 26:11 note "in instantiation of default argument for"
struct Clk { };
template <class T> struct O {
  template <class U, class V = typename U::Y> struct I;
  template <class U> struct J { template <class W, class X = typename W::Y> struct K; };
};
template <class T> template <class U, class V> struct O<T>::I { V v; };
template <class T> template <class U> template <class W, class X> struct O<T>::J<U>::K { X x; };
template <class T> struct O<T *> { template <class U, class V = typename U::Y> struct I; };
template <class T> template <class U, class V> struct O<T *>::I { V v; };
O<int>::I<Clk> a;
O<int>::J<int>::K<Clk> k;
O<int *>::I<Clk> b;
