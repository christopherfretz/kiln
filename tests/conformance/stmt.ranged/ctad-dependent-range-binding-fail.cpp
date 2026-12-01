// [stmt.ranged]/1, [dcl.type.class.deduct]/1, [temp.dep.type]/7 (WP-3916):
// range-for with a class-template placeholder loop variable over a dependent
// range (or with a template template parameter placeholder) keeps the loop
// variable's type as the dependent placeholder, so a call taking it resolves at
// instantiation where late ADL finds `int pick(H2<int> *)`, conflicting with
// the `return 0L;` return type deduction. Found by a tooling client.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 29:3 error "'auto' in return type deduced as 'long' here but deduced as 'int' in earlier return statement"
//@ diag: 56:11 note "in instantiation of function template specialization 'f<int>' requested here"
//@ diag: 36:3 error "'auto' in return type deduced as 'long' here but deduced as 'int' in earlier return statement"
//@ diag: 57:11 note "in instantiation of function template specialization 'f_const<int>' requested here"
//@ diag: 43:3 error "'auto' in return type deduced as 'long' here but deduced as 'int' in earlier return statement"
//@ diag: 58:11 note "in instantiation of function template specialization 'f_bound<1>' requested here"
//@ diag: 50:3 error "'auto' in return type deduced as 'long' here but deduced as 'int' in earlier return statement"
//@ diag: 59:11 note "in instantiation of function template specialization 'f_ttp<H2>' requested here"
template <class T> struct H2 {
  T t;
  constexpr H2(T x) : t(x) {}
};

long pick(const void *);

template <class T> auto f(T t) {
  T a[1] = {t};
  for (H2 h : a)
    return pick(&h);
  return 0L;
}

template <class T> auto f_const(T t) {
  T a[1] = {t};
  for (const H2 h : a)
    return pick(&h);
  return 0L;
}

template <int N> auto f_bound() {
  int a[N] = {1};
  for (H2 h : a)
    return pick(&h);
  return 0L;
}

template <template <class> class TT> auto f_ttp() {
  int a[1] = {1};
  for (TT h : a)
    return pick(&h);
  return 0L;
}

int pick(H2<int> *);
int pick(const H2<int> *);

auto u1 = f(1);
auto u2 = f_const(1);
auto u3 = f_bound<1>();
auto u4 = f_ttp<H2>();
