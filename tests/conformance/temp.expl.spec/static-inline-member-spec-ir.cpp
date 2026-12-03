// [temp.expl.spec]/1, [temp.expl.spec]/14, [dcl.inline]: IR linkage of
// `static inline` (including initializer-less) and `static constexpr` data
// member specializations and instantiations matches clang: unspecialized
// `static inline` is `linkonce_odr`, non-inline explicit specialization is
// strong `dso_local`, `inline` explicit specialization is `linkonce_odr`,
// `constexpr` explicit specialization is `weak_odr`, declaration-only explicit
// specialization is `external`, and a non-`constexpr` explicit specialization
// of a `static constexpr` member does not inherit `inline`.
//@ std: c++20
//@ expect: ir
template <class T> struct M {
  static inline int a;
};
template <> int M<char>::a = 5;
template <> inline int M<short>::a = 7;
template <> int M<long>::a;

template <class T> struct M2 {
  static inline int b = 1;
};
template <> int M2<char>::b = 5;
template <> inline int M2<short>::b;
template <> int M2<short>::b = 8;

template <class T> struct M3 {
  static constexpr int c = 1;
};
template <> constexpr int M3<char>::c = 5;
template <> const int M3<short>::c = 6;
template <> const int M3<long>::c;

int use_a() {
  return M<int>::a + M<char>::a + M<short>::a + M<long>::a + M2<char>::b +
         M2<short>::b + M3<long>::c;
}
const int *addr_c1() { return &M3<char>::c; }
const int *addr_c2() { return &M3<short>::c; }
const int *addr_c3() { return &M3<long>::c; }
