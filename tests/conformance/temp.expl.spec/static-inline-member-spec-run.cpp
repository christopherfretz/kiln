// [temp.expl.spec]/1, [temp.expl.spec]/14, [temp.inst]/4: explicit
// specializations of `static inline` (with or without an in-class initializer)
// and C++17+ `static constexpr` data members replace the deferred in-class
// definition instead of being diagnosed as a redefinition.
//@ std: c++20
//@ expect: run
//@ strict-diags
//@ stdout: 0 5 7 9 11 1 5 6
#include <cstdio>

struct Incomplete;

template <class T> struct M {
  static inline int a;
};
template <> int M<char>::a = 5;
template <> int M<long>::a;
template <> int M<long>::a = 9;
template <> int M<double>::a = 11;
template <> int M<double>::a;

template <class T> struct M2 {
  static inline int a = 1;
};
template <> inline int M2<short>::a = 7;

template <class T> struct M3 {
  static constexpr int c = 1;
};
template <> constexpr int M3<char>::c = 5;
template <> const int M3<short>::c = 6;
static_assert(M3<char>::c == 5);

template <class T> struct Lazy {
  static inline T a;
};
Lazy<Incomplete> lazy_unused;

int main() {
  printf("%d %d %d %d %d %d %d %d\n", M<int>::a, M<char>::a, M2<short>::a,
         M<long>::a, M<double>::a, M3<int>::c, M3<char>::c, M3<short>::c);
}
