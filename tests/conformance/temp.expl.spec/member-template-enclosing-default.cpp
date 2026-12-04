// [temp.expl.spec], [dcl.fct.default]: the inherited default uses the
// enclosing class specialization's arguments and the function's arguments.
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags

template<int N> struct Arg {
  static constexpr int value = N;
  template<class U> using Array = char[N * U::value];
};

template<class T> struct Outer {
  template<class U>
  static constexpr int f(int n = sizeof(typename T::template Array<U>));
};

template<> template<class U>
constexpr int Outer<Arg<7>>::f(int n) { return n; }

static_assert(Outer<Arg<7>>::f<Arg<2>>() == 14);
static_assert(Outer<Arg<7>>::f<Arg<3>>() == 21);
static_assert(Outer<Arg<7>>::f<Arg<4>>(5) == 5);
