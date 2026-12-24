// [temp.param]/18 (the default template argument), [temp.constr.atomic]/3: a
// constraint of a lambda in a default template argument names the parameter
// `X` before it, whose argument is known where the default is used. X is int
// (the constraint is true) and then char (it is false); the lambda's own Q is
// char both times, so a constraint left unchecked, one always false and one
// that reads Q for X all fail (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 leave the constraint of `plain` unchecked, read Q for X in the members, and crash on the others
//@ skip(gcc): g++ 13 and 14 reject `in_generic_lambda`; g++ 16.1 passes
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

// 1 where the constraint holds, 4 where it does not.
template <class T> int value() {
  auto l = []<class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))>(X) { return D; };
  return l(1) * 10 + l('a');
}
template <class T> int type() {
  auto l = []<class X, class D = decltype(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))>(X) { return (int)sizeof(D); };
  return l(1) * 10 + l('a');
}
// The inner lambda is not generic: its constraint is checked as well.
template <class T> int plain() {
  auto l = []<class X, int D = (int)sizeof(Over{[](char) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))>(X) { return D; };
  return l(1) * 10 + l('a');
}
// The default is the closure type, called later.
template <class T> int closure() {
  auto l = []<class X, class D = decltype(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 1; }, [](...) { return 4; }})>(X) { return D()('b'); };
  return l(1) * 10 + l('a');
}
template <class T> int in_generic_lambda() {
  auto l = []<class X>(X) { return []<class Y, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))>(Y) { return D; }(0L); };
  return l(1) * 10 + l('a');
}
// A default function argument.
template <class T> int function_argument() {
  auto l = []<class X>(X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))) { return D; };
  return l(1) * 10 + l('a');
}
// The templates of a class template.
template <class T> struct S {
  template <class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))> static int f(X) { return D; }
  template <class X, int D = (int)sizeof(Over{[](char) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))> static int plain(X) { return D; }
  template <class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))> struct M {
    static constexpr int v = D;
  };
  template <class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))> using A = char[D];
  template <class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}('b'))> static constexpr int v = D;
};
// A false constraint makes the default invalid.
template <class T> constexpr bool valid = requires { []<class X, int D = (int)sizeof([](auto) requires (sizeof(X) == 4) { return 0; }(0))>(X) { return D; }(T()); };
static_assert(valid<int> && !valid<char>);

int main() {
  if (value<int>() != 14) return 1;
  if (type<int>() != 14) return 2;
  if (plain<int>() != 14) return 3;
  if (closure<int>() != 14) return 4;
  if (in_generic_lambda<int>() != 14) return 5;
  if (function_argument<int>() != 14) return 6;
  if (S<int>::f(1) != 1 || S<int>::f('a') != 4) return 7;
  if (S<int>::plain(1) != 1 || S<int>::plain('a') != 4) return 8;
  if (S<int>::M<int>::v != 1 || S<int>::M<char>::v != 4) return 9;
  if (sizeof(S<int>::A<int>) != 1 || sizeof(S<int>::A<char>) != 4) return 10;
  if (S<int>::v<int> != 1 || S<int>::v<char> != 4) return 11;
  return 0;
}
