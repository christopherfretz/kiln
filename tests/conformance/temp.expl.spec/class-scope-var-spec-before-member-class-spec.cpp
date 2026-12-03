// [temp.expl.spec]/2,17 (CWG 727, WP-4061): instantiating the
// qualifier of a member class specialization also instantiates the
// preceding class-scope variable template specialization.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct O {
  template<class U> struct I { static constexpr int value = 1; };
  template<class U> static constexpr int v = 1;
  template<> constexpr int v<int> = 2;
};

template<> template<> struct O<char>::I<short> { static constexpr int value = 3; };

static_assert(O<char>::I<short>::value == 3);
static_assert(O<char>::I<int>::value == 1);
static_assert(O<char>::v<int> == 2 && O<char>::v<short> == 1);
