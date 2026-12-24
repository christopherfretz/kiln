// discarded-local-class-order-run.cpp's forms whose order differs in C++20 too
// (WP-5852, WP-5982): aggregates initialized with {} and default arguments.
// clang 22: 1 2; kiln before WP-5852: 1 2; kiln: 2 1.
//@ expect: run
//@ std: c++20
//@ min-oracle: 22
//@ xfail(kiln): WP-5982, a local class's member function in a discarded statement starts what it names
extern "C" int printf(const char *, ...);
int order[40], n;
int start(int i) { return order[n++] = i; }
template <int N> struct Id {};
template <class T> struct X;
template <int N> struct X<Id<N>> { static int m; };
template <int N> int X<Id<N>>::m = start(N);
template <class T> int g() { return X<T>::m; }
struct Any {
  int *p;
  template <class T> Any(T) : p(&X<T>::m) {}
};
template <class T> int gd(T, int = g<T>()) { return 0; }
template <class T> struct G { Any any = T(); };
template <class T> struct NG { G<T> g{}; };
template <class T> int hh(T, int = gd(T())) { return 0; }

inline void discarded1() {
  if constexpr (false) {
    G<Id<1>> v{};
    struct R { int f() { return g<Id<2>>(); } };
  }
}
inline void discarded2() {
  if constexpr (false) {
    NG<Id<3>> v{};
    struct R { int f() { return g<Id<4>>(); } };
  }
}
inline void discarded3() {
  if constexpr (false) {
    gd(Id<5>());
    struct R { int f() { return g<Id<6>>(); } };
  }
}
inline void discarded4() {
  if constexpr (false) {
    hh(Id<7>());
    struct R { int f() { return g<Id<8>>(); } };
  }
}
inline void discarded5() {
  if constexpr (false) {
    struct Q { int f() { return gd(Id<9>()); } };
    struct R { int f() { return g<Id<10>>(); } };
  }
}
void later1() {
  G<Id<1>> v{};
  struct R { int f() { return g<Id<2>>(); } };
}
void later2() {
  NG<Id<3>> v{};
  struct R { int f() { return g<Id<4>>(); } };
}
void later3() {
  gd(Id<5>());
  struct R { int f() { return g<Id<6>>(); } };
}
void later4() {
  hh(Id<7>());
  struct R { int f() { return g<Id<8>>(); } };
}
void later5() {
  struct Q { int f() { return gd(Id<9>()); } };
  struct R { int f() { return g<Id<10>>(); } };
}

int main() {
  int at[11] = {}, bad = 0;
  for (int i = 0; i < n; ++i) at[order[i]] = i + 1;
  for (int k = 1; k <= 5; ++k)
    if (!at[2 * k - 1] || at[2 * k - 1] > at[2 * k]) {
      printf("%d: at %d and %d\n", k, at[2 * k - 1], at[2 * k]);
      bad = 1;
    }
  return bad;
}
