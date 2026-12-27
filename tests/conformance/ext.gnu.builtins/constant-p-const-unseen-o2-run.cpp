// WP-5909: calls in a statement expression that `__builtin_constant_p` counts
// as an effect although the function, or the pointer called, has the attribute
// `const`: 0, where clang answers 1 at -O2 (docs/status/deviations.md,
// WP-6386).
//@ expect: run
//@ skip(clang): clang 19/22 answer 1 for the four calls
//@ std: c++20
//@ args: -O2 -Wno-everything
//@ stdout: 0000 0
extern "C" int printf(const char *, ...);
#define F static inline __attribute__((always_inline)) int
int calls;
int call(int i) { ++calls; return i; }
int plain(int i) { return i + 1; }
template <class T> struct Conv {
  static int twice(T);
  static int thrice(T);
};
template <class T> __attribute__((const)) int Conv<T>::twice(T i) { return 2 * i; }
template <> __attribute__((const)) int Conv<int>::thrice(int i) { return 3 * i; }
F member(int a) { return __builtin_constant_p(({ int r = Conv<int>::twice(a); r; })); }
F specialized(int a) { return __builtin_constant_p(({ int r = Conv<int>::thrice(a); r; })); }
template <class T> F pointer(T a) {
  int (*f)(int) __attribute__((const)) = plain;
  return __builtin_constant_p(({ int r = f(a); r; }));
}
F nested(int a) { return __builtin_constant_p(({ __builtin_constant_p(call(a)); })); }
int main() {
  printf("%d%d%d%d ", member(3), specialized(3), pointer(3), nested(3));
  printf("%d\n", calls);
}
