// [temp.constr.atomic]/3: a lambda in the type of a member alias template or of
// a member variable template, or in a default template argument, whose body
// names the parameter `X` of the member template. A constraint in the body that
// is false for every use must choose the other overload, one that is true must
// not; and a body that needs nothing of `X` runs (WP-5697). The type of a
// non-type parameter: crates/kiln_driver/tests/rebuilt_lambda_parameter_type.rs.
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 reject the generic lambda whose body names `X`
//@ skip(gcc): g++ 13 and 14 reject a lambda in a lambda of a default template argument; g++ 16.1 passes
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

template <class T> struct S {
  template <class X> using alias_no = decltype([](int) { return Over{[](auto) requires (sizeof(X) == 9) { return 1; }, [](...) { return 4; }}(0); });
  template <class X> static constexpr decltype([](int) { return Over{[](auto) requires (sizeof(X) == 9) { return 1; }, [](...) { return 4; }}(0); }) variable_no = {};
  template <class X, class D = decltype([](int) { return Over{[](auto) requires (sizeof(X) == 9) { return 1; }, [](...) { return 4; }}(0); })> static int argument_no(X) { return D()(0); }
  template <class X> using alias_yes = decltype([](int) { return Over{[](auto) requires (sizeof(X) < 9) { return 1; }, [](...) { return 4; }}(0); });
  template <class X> static constexpr decltype([](int) { return Over{[](auto) requires (sizeof(X) < 9) { return 1; }, [](...) { return 4; }}(0); }) variable_yes = {};
  template <class X, class D = decltype([](int) { return Over{[](auto) requires (sizeof(X) < 9) { return 1; }, [](...) { return 4; }}(0); })> static int argument_yes(X) { return D()(0); }
  template <class X, class D = decltype([](int) { using Y = X; return 7; })> static int type(X) { return D()(0); }
  template <class X, class D = decltype([](int) { X x; return 7; })> static int object(X) { return D()(0); }
  template <class X, class D = decltype([](auto) { using Y = X; return 7; })> static int generic(X) { return D()(0); }
};
template <class T> inline auto variable = []<class X, class D = decltype([](int) { using Y = X; return 7; })>(X) { return D()(0); };

int main() {
  if (S<int>::alias_no<int>()(0) != 4 || S<int>::alias_no<char>()(0) != 4) return 1;
  if (S<int>::alias_yes<int>()(0) != 1 || S<int>::alias_yes<char>()(0) != 1) return 2;
  if (S<int>::variable_no<int>(0) != 4 || S<int>::variable_no<char>(0) != 4) return 3;
  if (S<int>::variable_yes<int>(0) != 1 || S<int>::variable_yes<char>(0) != 1) return 4;
  if (S<int>::argument_no(1) != 4 || S<int>::argument_no('a') != 4) return 5;
  if (S<int>::argument_yes(1) != 1 || S<int>::argument_yes('a') != 1) return 6;
  if (S<int>::type(1) != 7 || S<int>::type('a') != 7) return 7;
  if (S<int>::object(1) != 7 || S<int>::object('a') != 7) return 8;
  if (S<int>::generic(1) != 7 || S<int>::generic('a') != 7) return 9;
  if (variable<int>(1) != 7 || variable<int>('a') != 7) return 10;
  return 0;
}
