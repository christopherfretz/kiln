// [over.match.class.deduct]/3: as p3-alias-guide-waiting-copy-wp5676b.cpp,
// with an equivalent requires-expression written earlier in the program, in
// another class's variable template or alias template. The canonical argument
// holds the earlier one, which nothing waits for: the deduced type must not
// read `T` for `O` there either (`Box<Z, false>`). WP-6138.
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang 22 accepts the program, clang 19 has other errors
//@ diag: 23:9 error "kiln: internal error: class template argument deduction through 'M<Y>::A' meets a requires-expression that waits for template arguments (not implemented)"
//@ diag: 34:9 error "kiln: internal error: class template argument deduction through 'M<Y>::A' meets a requires-expression that waits for template arguments (not implemented)"
struct Y { char c[1]; };
struct Z { char c[2]; };
template <bool B> struct Yes { static constexpr bool v = B; };
template <class T, bool B> struct Box { Box(T) {} static constexpr bool v = B; };
namespace variable_template {
template <class O> struct Earlier {
  template <class T> static constexpr bool v =
      Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>::v;
};
template <class O> struct M {
  template <class T> using A = Box<T, requires { requires sizeof(T) == 2; requires sizeof(O) == 1; }>;
};
M<Y>::A a(Z{});
}
namespace alias_template {
struct Y1 { char c[1]; };
template <class O> struct Earlier {
  template <class T>
  using A = Yes<requires { requires sizeof(T) == 2; requires sizeof(O) == sizeof(Y1); }>;
};
template <class O> struct M {
  template <class T> using A = Box<T, requires { requires sizeof(T) == 2; requires sizeof(O) == sizeof(Y1); }>;
};
M<Y>::A a(Z{});
}
