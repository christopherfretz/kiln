// [temp.dep.expr]/3, [expr.new]/2, [dcl.type.class.deduct]/2 (WP-3880): a
// new-expression whose allocated type is a placeholder for a deduced class
// type, with a type-dependent initializer, is type-dependent, so
// `auto *p = new H2(t)` keeps `auto *` in the pattern and deduces
// `H2<int> *` at instantiation (also `auto p` and `new H2{t}`). With only a
// dependent placement argument the initializer deduces `H2<int>` in the
// pattern. Found by a tooling client.
//@ expect: run
//@ std: c++20
//@ strict-diags
//@ stdout: 1 2 3 4
extern "C" int printf(const char *, ...);
inline void *operator new(__SIZE_TYPE__, void *p) noexcept { return p; }
template <class T> struct H2 {
  T v;
  H2(T x) : v(x) {}
};
template <class T> int f(T t) {
  auto *p = new H2(t);
  static_assert(__is_same(decltype(p), H2<T> *));
  int r = p->v;
  delete p;
  return r;
}
template <class T> int f2(T t) {
  auto p = new H2(t);
  H2<T> *q = p;
  int r = q->v;
  delete p;
  return r;
}
template <class T> int f3(T t) {
  auto *p = new H2{t};
  int r = p->v;
  delete p;
  return r;
}
template <class P> int g(P buf) {
  auto *p = new (buf) H2(4);
  static_assert(__is_same(decltype(p), H2<int> *));
  return p->v;
}
alignas(H2<int>) unsigned char storage[sizeof(H2<int>)];
int main() {
  printf("%d %d %d %d\n", f(1), f2(2), f3(3), g(static_cast<void *>(storage)));
}
