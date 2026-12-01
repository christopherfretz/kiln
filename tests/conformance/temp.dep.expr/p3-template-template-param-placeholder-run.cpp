// [temp.dep.expr]/3, [dcl.type.class.deduct]/2 (WP-3880): a placeholder
// for a deduced class type naming a template template parameter is
// dependent, so `TT(i)`, `TT{i}` and `new TT(i)` are type-dependent, and
// `TT x(i)` declares a variable of dependent type, in the pattern; each
// deduces from the argument for `TT` at instantiation (the shape of
// libc++'s `ranges::to` deducer). Found by a tooling client.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
template <class T> struct H2 {
  T v;
  H2(T x) : v(x) {}
};
template <template <class> class TT> auto mk(int i) { return TT(i); }
template <template <class> class TT> auto mk_list(int i) { return TT{i}; }
template <template <class> class TT> auto mk_new(int i) { return new TT(i); }
template <template <class> class TT> int mk_var(int i) {
  TT x(i);
  static_assert(__is_same(decltype(x), TT<int>));
  return x.v;
}
static_assert(__is_same(decltype(mk<H2>(1)), H2<int>));
static_assert(__is_same(decltype(mk_list<H2>(1)), H2<int>));
static_assert(__is_same(decltype(mk_new<H2>(1)), H2<int> *));
int main() {
  H2<int> *p = mk_new<H2>(3);
  printf("%d %d %d %d\n", mk<H2>(1).v, mk_list<H2>(2).v, p->v, mk_var<H2>(4));
  delete p;
}
