// [temp.inst]/4, [dcl.constexpr]/1, [temp.expl.spec]/2 (C++14, CWG 727, WP-4175):
// In C++14, explicit `inline` / `inline constexpr` dependent-type in-class
// member variable template specializations are diagnosed when used, while
// non-inline `constexpr` requires an initializer immediately.
//@ expect: compile-fail
//@ std: c++14

struct ND {
  ND(int);
};

template <class U> struct T {
  template <class X> static inline U u{1};
  template <> inline U u<int>;
};

template <class U> struct C {
  template <class X> static constexpr U k = 1;
  template <> constexpr U k<int>;
};

template <class U> struct CI {
  template <class X> static inline constexpr U k = 1;
  template <> inline constexpr U k<int>;
};

template <class U> struct R {
  template <class X> static inline U r = 1;
  template <> inline U r<int>;
};

auto* p_nd = &T<ND>::u<int>;
C<int> c_int;
int x_ki = CI<int>::k<int>;
int x_const = R<const int>::r<int>;
int x_ref = R<int&>::r<int>;
