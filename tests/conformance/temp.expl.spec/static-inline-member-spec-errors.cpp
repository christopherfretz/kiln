// [temp.expl.spec]/1, /7: duplicate explicit specializations of a `static
// inline` data member are still rejected as redefinitions; explicit
// specialization after implicit or explicit instantiation is rejected as
// specialization after instantiation; and replacing a C++17+ `static constexpr`
// member with a non-`constexpr` explicit specialization drops `constexpr`.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 26:26 error "redefinition of 'a'"
//@ diag: 25:26 note "previous definition is here"
//@ diag: 28:32 error "redefinition of 'a'"
//@ diag: 27:32 note "previous definition is here"
//@ diag: 31:27 error "explicit specialization of 'a' after instantiation"
//@ diag: 30:36 note "implicit instantiation first required here"
//@ diag: 34:26 error "explicit specialization of 'a' after instantiation"
//@ diag: 33:24 note "explicit instantiation first required here"
//@ diag: 37:28 error "explicit specialization of 'a' after instantiation"
//@ diag: 36:17 note "explicit instantiation first required here"
//@ diag: 43:18 error "constexpr variable 'x' must be initialized by a constant expression"
//@ diag: 43:22 note "read of non-constexpr variable 'd' is not allowed in a constant expression"
//@ diag: 42:35 note "declared here"
template <class T> struct M {
  static inline int a;
};
template <> int M<char>::a = 5;
template <> int M<char>::a = 6;
template <> inline int M<int>::a = 5;
template <> inline int M<int>::a = 5;

int use_short() { return M<short>::a; }
template <> int M<short>::a = 5;

extern template struct M<long>;
template <> int M<long>::a = 5;

template struct M<double>;
template <> int M<double>::a = 5;

template <class T> struct C {
  static constexpr double d = 1.0;
};
template <> const double C<char>::d = 5.0;
constexpr double x = C<char>::d;
