// [temp.expl.spec]/2,17 (CWG 727, WP-4061): class-scope class and
// function template specializations are replayed while resolving an
// out-of-line member class specialization's qualifier.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct O {
  template<class U> struct I { static constexpr int value = 1; };
  template<class U> struct C { static constexpr int value = 2; };
  template<> struct C<int> { static constexpr int value = 3; };
  template<class U> static constexpr int f(U) { return 4; }
  template<> constexpr int f<int>(int) { return 5; }
};

template<> template<> struct O<char>::I<short> { static constexpr int value = 6; };

static_assert(O<char>::I<short>::value == 6);
static_assert(O<char>::C<int>::value == 3 && O<char>::C<short>::value == 2);
static_assert(O<char>::f(1) == 5 && O<char>::f(1L) == 4);
