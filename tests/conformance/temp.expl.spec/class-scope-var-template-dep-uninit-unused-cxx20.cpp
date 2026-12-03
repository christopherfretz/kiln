// [temp.inst]/4, [temp.expl.spec]/2 (C++20, CWG 727, WP-4175):
// Dependent-type uninitialized in-class `inline` / `constexpr` explicit
// specializations of member variable templates defer initialization until used.
//@ expect: compile-ok
//@ std: c++20

struct ND {
  ND(int);
};

struct DC {
  int x = 11;
  constexpr DC() = default;
};

template <class U> struct T {
  template <class X> static inline U u{1};
  template <> inline U u<int>;
  template <> static inline U u<long>;
};

template <class U> struct C {
  template <class X> static constexpr U k = 1;
  template <> constexpr U k<int>;
  template <> static constexpr U k<long>;
};

template <class U> struct R {
  template <class X> static inline U r = 1;
  template <> inline U r<int>;
};

template <class U> struct Outer {
  struct Inner {
    template <class X> static inline U u{1};
    template <> inline U u<int>;
  };
};

T<ND> t_nd;
C<int> c_int;
R<const int> rc;
R<int&> rr;
Outer<ND>::Inner oi;

unsigned long sz1 = sizeof(T<ND>::u<int>);
unsigned long sz2 = sizeof(C<int>::k<int>);
unsigned long sz3 = sizeof(R<const int>::r<int>);
unsigned long sz4 = sizeof(R<int&>::r<int>);

constexpr int dc_x = C<DC>::k<int>.x;
static_assert(dc_x == 11);
