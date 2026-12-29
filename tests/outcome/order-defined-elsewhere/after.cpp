namespace app {
template<int> struct A {
  void f() {}
  __attribute__((always_inline)) void s() { f(); }
};
extern template struct A<0>;
void g(A<0>& a) { a.f(); a.s(); }
extern inline __attribute__((gnu_inline)) int h() { return 1; }
extern inline __attribute__((gnu_inline, always_inline)) int i() { return h(); }
int k() { return h() + i(); }
struct K {
  virtual void key();
  virtual int in() { return 1; }
};
int l(K& k) { return k.K::in(); }
}
