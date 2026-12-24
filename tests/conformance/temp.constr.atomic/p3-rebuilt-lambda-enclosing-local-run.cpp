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
//@ skip(gcc): g++ 13, 14 and 16 crash on a constraint that names a local of type T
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
template <class T, int N> bool by_copy() {
  T v{};
  return noexcept([v]<class X>(X) noexcept(sizeof(Over{[v]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
}
template <class T, int N> bool by_reference() {
  T v{};
  return noexcept([&v]<class X>(X) noexcept(sizeof(Over{[&v]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) == 1) {}(T()));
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
  return sizeof([]<class X>(X) -> decltype(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) { return {}; }(T())) == 1;
}
template <class T, int N> bool default_template_argument() {
  T v{};
  return []<class X, int D = (int)sizeof(Over{[]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b'))>(X) { return D; }(T()) == 1;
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
  return sizeof([]<class X>(X) -> decltype(Over{[](char) requires (sizeof(v) + sizeof(X) == N) { return 'a'; }, [](...) { return 1; }}('b')) { return {}; }(T())) == 1;
}

// The constraint is first checked after the function has returned.
template <class T, int N> auto returned_default() {
  T v{};
  return []<class X, class D = decltype([]<class Q>(Q) requires (sizeof(v) + sizeof(X) == N) { return 1; })>(X) { return D(); }(T());
}
template <class T, int N> auto returned_type() {
  T v{};
  return []<class X>(X) -> decltype([](char) requires (sizeof(v) + sizeof(X) == N) { return 1; }) { return {}; }(T());
}
template <class D> constexpr bool callable(D d) { return requires { d('b'); }; }

int main() {
  if (!variable<int, 8>() || variable<int, 9>()) return 1;
  if (!not_dependent<int, 8>() || not_dependent<int, 9>()) return 2;
  if (!static_variable<int, 8>() || static_variable<int, 9>()) return 3;
  if (!constexpr_variable<int, 8>() || constexpr_variable<int, 9>()) return 4;
  if (!local_class<int, 8>() || local_class<int, 9>()) return 5;
  if (!enumerator<int, 8>() || enumerator<int, 9>()) return 6;
  if (!binding<int, 8>() || binding<int, 9>()) return 7;
  if (!by_copy<int, 8>() || by_copy<int, 9>()) return 8;
  if (!by_reference<int, 8>() || by_reference<int, 9>()) return 9;
  if (!capture_default<int, 8>() || capture_default<int, 9>()) return 10;
  if (!init_capture<int, 8>() || init_capture<int, 9>()) return 11;
  if (!trailing_return<int, 8>() || trailing_return<int, 9>()) return 12;
  if (!default_template_argument<int, 8>() || default_template_argument<int, 9>()) return 13;
  if (!default_function_argument<int, 8>() || default_function_argument<int, 9>()) return 14;
  if (!body<int, 8>() || body<int, 9>()) return 15;
  if (!plain_noexcept<int, 8>() || plain_noexcept<int, 9>()) return 16;
  if (!plain_trailing_return<int, 8>() || plain_trailing_return<int, 9>()) return 17;
  if (!callable(returned_default<int, 8>()) || callable(returned_default<int, 9>())) return 18;
  if (!callable(returned_type<int, 8>()) || callable(returned_type<int, 9>())) return 19;
  return 0;
}
