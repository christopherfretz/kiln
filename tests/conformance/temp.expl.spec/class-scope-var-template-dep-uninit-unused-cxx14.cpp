// [temp.inst]/4, [temp.expl.spec]/2 (C++14, CWG 727, WP-4175):
// Explicit `inline` (and `inline constexpr`) in-class explicit specializations
// of member variable templates with dependent type defer initialization until
// used in C++14 as well.
//@ expect: compile-ok
//@ std: c++14

struct ND {
  ND(int);
};

template <class U> struct T {
  template <class X> static inline U u{1};
  template <> inline U u<int>;
};

template <class U> struct C {
  template <class X> static inline constexpr U k = 1;
  template <> inline constexpr U k<int>;
};

template <class U> struct R {
  template <class X> static inline U r = 1;
  template <> inline U r<int>;
};

T<ND> t_nd;
C<int> c_int;
R<const int> rc;
R<int&> rr;
