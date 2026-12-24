// The form of discarded-local-class-order-run.cpp that differs at level 19 too
// (WP-5852, WP-5982): a defaulted constructor declared noexcept.
// clang 19 and 22: 1 2; kiln before WP-5852: 1 2; kiln: 2 1.
//@ expect: run
//@ std: c++17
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
template <class T> struct Bn { Any any = T(); int z; Bn() noexcept = default; };

inline void discarded1() {
  if constexpr (false) {
    Bn<Id<1>> v;
    struct R { int f() { return g<Id<2>>(); } };
  }
}
void later1() {
  Bn<Id<1>> v;
  struct R { int f() { return g<Id<2>>(); } };
}

int main() {
  int at[3] = {}, bad = 0;
  for (int i = 0; i < n; ++i) at[order[i]] = i + 1;
  for (int k = 1; k <= 1; ++k)
    if (!at[2 * k - 1] || at[2 * k - 1] > at[2 * k]) {
      printf("%d: at %d and %d\n", k, at[2 * k - 1], at[2 * k]);
      bad = 1;
    }
  return bad;
}
