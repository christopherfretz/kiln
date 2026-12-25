// [temp.constr.atomic]/3, [expr.prim.lambda.capture]/7: the constraint of a
// lambda in the declarator (or a default argument, or the body) of a generic
// lambda in a function template names a local of the function, or a capture of
// it, next to the outer lambda's X. V is the local's size and X's added: N is
// that sum (true) or one more (false). Q is char and X is int, so a
// constraint left unchecked, one always false and one that reads Q for X all
// fail (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on most of these functions
//@ skip(gcc): g++ 13 and 14 reject a capture-default in an exception specification; g++ 16 crashes on a constraint that names a local of type T
template <int N> struct Size {
  char c[N];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;

// In the exception specification: a variable, a static and a constexpr one, a
// class, an enumerator, a structured binding, each capture.
template <class T, int N> bool variable() {
  T v{};
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool not_dependent() {
  int v = 0;
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool static_variable() {
  static T v{};
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool constexpr_variable() {
  constexpr int v = sizeof(T);
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (v + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool local_class() {
  struct v {
    T a;
  };
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool enumerator() {
  enum { v = sizeof(T) };
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (v + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool binding() {
  struct P {
    T a;
    char b;
  } p{};
  auto [v, w] = p;
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool capture_default() {
  T v{};
  return noexcept([=]<class X>(X) noexcept(sizeof(Over{[=]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool init_capture() {
  return noexcept([v = T()]<class X>(X) noexcept(sizeof(Over{[v = T()]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}

// The other places, with a generic inner lambda and with one that is not.
template <class T, int N> bool trailing_return() {
  T v{};
  return sizeof([]<class X>(X) -> Size<sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b'))> { return {}; }(T())) == 1;
}
template <class T, int N> bool default_function_argument() {
  T v{};
  return []<class X>(X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b'))) { return D; }(T()) == 1;
}
template <class T, int N> bool body() {
  T v{};
  return []<class X>(X) { return (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')); }(T()) == 1;
}
template <class T, int N> bool plain_noexcept() {
  T v{};
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[](char) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool plain_trailing_return() {
  T v{};
  return sizeof([]<class X>(X) -> Size<sizeof(Over{[](char) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b'))> { return {}; }(T())) == 1;
}

int main() {
  if (!variable<int, 8>() || variable<int, 9>()) return 1;
  if (!not_dependent<int, 8>() || not_dependent<int, 9>()) return 2;
  if (!static_variable<int, 8>() || static_variable<int, 9>()) return 3;
  if (!constexpr_variable<int, 8>() || constexpr_variable<int, 9>()) return 4;
  if (!local_class<int, 8>() || local_class<int, 9>()) return 5;
  if (!enumerator<int, 8>() || enumerator<int, 9>()) return 6;
  if (!binding<int, 8>() || binding<int, 9>()) return 7;
  if (!capture_default<int, 8>() || capture_default<int, 9>()) return 8;
  if (!init_capture<int, 8>() || init_capture<int, 9>()) return 9;
  if (!trailing_return<int, 8>() || trailing_return<int, 9>()) return 10;
  if (!default_function_argument<int, 8>() || default_function_argument<int, 9>()) return 11;
  if (!body<int, 8>() || body<int, 9>()) return 12;
  if (!plain_noexcept<int, 8>() || plain_noexcept<int, 9>()) return 13;
  if (!plain_trailing_return<int, 8>() || plain_trailing_return<int, 9>()) return 14;
  return 0;
}
