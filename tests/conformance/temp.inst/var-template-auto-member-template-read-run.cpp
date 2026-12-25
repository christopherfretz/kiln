//@ expect: run
//@ std: c++20
//@ stdout: 1 | 3
//@ skip(clang): 22 starts x before the variable it reads, 19 has no type for it
// WP-6511: a member template of a class template's instance. x starts after the
// variable its initializer reads, as with g++ 14 and 16.1
// (docs/status/deviations.md).
extern "C" int printf(const char *, ...);
int e(int i) { return printf("%d ", i), i; }
template <class T> inline int base = e(1);
template <class U> struct M {
  template <class T> static inline auto x = base<T> + 1;
};
template <class T> inline auto reader = M<T>::template x<T> + 1;
int q() { return reader<int>; }
int main() { printf("| %d\n", q()); }
