// The signatures of ../braced-element-two-units-run.cpp. `NAME(f, x, v)`
// defines a template whose return type is that of `x.n` and that returns v.
struct C {
  int n;
  constexpr C(int v = 0) : n(v) {}
  constexpr C(const C &o) : n(o.n) {}
  constexpr int g() const { return n; }
};
typedef int (*P)(int);
#define SIZE ((int)sizeof(T))
#define DEFINE(f, x, v) template <class T> auto f(T) -> decltype(x.n) { return v; }
#define DEFINE_BOUND(f, x, v) template <class T> int f(T, int (*)[x.g()] = nullptr) { return v; }
