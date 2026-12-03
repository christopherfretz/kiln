// [temp.expl.spec]/2,17 (CWG 727, WP-4061): parsing a qualified member
// function or variable template specialization can also instantiate a
// class-scope variable template specialization in its qualifier.
//@ expect: compile-ok
//@ strict-diags
//@ args: -std=c++20

template<class T> struct O {
  template<class U> static constexpr int f(U) { return 1; }
  template<class U> static constexpr int v = 2;
  template<> constexpr int v<int> = 3;
};

template<> template<> constexpr int O<char>::f<short>(short) { return 4; }
template<> template<> constexpr int O<long>::v<short> = 5;

static_assert(O<char>::f(short{}) == 4 && O<char>::f(int{}) == 1);
static_assert(O<long>::v<short> == 5 && O<long>::v<int> == 3);
