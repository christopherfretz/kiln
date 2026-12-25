// [temp.constr.atomic]/3: known limits of kiln (WP-6185). A generic lambda
// stands in a place where it is rebuilt without the level of the template
// parameter `X` its constraint names, and reads its own argument, an int, for
// `X`. `X` is int and then char; the constraint `sizeof(X) == 4` is true and
// then false, so 1 and 4 are right everywhere, and g++ 14.2 and 16.1 give
// them (14.2 rejects `parameter_type`). The checks pin today's answers, 1 and 1,
// to show when one changes. spec/sema-lambda.md §9 has the positions where
// the lambda waits for the level (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 have other limits
//@ skip(gcc): g++ gives the right answers
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N> struct C {
  char c[N];
};
// 1 where `d` can be called with an int, 4 where it cannot.
template <class D> constexpr int call(D d) {
  if constexpr (requires { d(0); })
    return 1;
  else
    return 4;
}

template <class T> struct S {
  template <class X, class D = decltype([](auto) requires (sizeof(X) == 4) { return 1; })> static int argument(X) { return call(D()); }
  template <class X> using alias = decltype([](auto) requires (sizeof(X) == 4) { return 1; });
  template <class X> static constexpr decltype([](auto) requires (sizeof(X) == 4) { return 1; }) variable = {};
  template <class X, decltype([](auto) requires (sizeof(X) == 4) { return 1; }) V = {}> static int parameter_type(X) { return call(V); }
  template <class X, int D = (int)sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(0))> static int value(X) { return D; }
};
template <class T> int returned() {
  auto l = []<class X>(X) -> decltype([](auto) requires (sizeof(X) == 4) { return 1; }) { return {}; };
  return call(l(1)) * 10 + call(l('a'));
}

// The constraint of a lambda that is not generic is not checked at all: in a
// requires-clause (WP-6411), and at clang 19 compatibility in the body of a
// generic lambda and in the declarator of one that stands in such a body.
template <class X> requires (sizeof(Over{[](int) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1)) == 1) int clause(X) { return 1; }
int clause(...) { return 4; }
template <class T> int body() {
  return [](auto) { return (int)sizeof(Over{[](int) requires (sizeof(T) == 4) { return 'a'; }, [](...) { return 1; }}(1)); }(0);
}
// The outer generic lambda stands in the body of another one: its exception
// specification, return type and parameter type. A generic lambda in place of
// `[](int)` is an internal error there at clang 19 compatibility
// (p3-rebuilt-lambda-limit-nested-body-*-neg.cpp).
template <class T> int nested() {
  return [](auto) {
    auto l = []<class X>(X) noexcept(sizeof(Over{[](int) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1)) == 1) {};
    return (noexcept(l(1)) ? 1 : 4) * 10 + (noexcept(l('a')) ? 1 : 4);
  }(0);
}
template <class T> int nested_return() {
  return [](auto) {
    auto l = []<class X>(X) -> C<sizeof(Over{[](int) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; };
    return (int)(sizeof(l(1)) * 10 + sizeof(l('a')));
  }(0);
}
template <class T> int nested_parameter() {
  return [](auto) {
    auto l = []<class X>(X, C<sizeof(Over{[](int) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1))> *p) { return (int)sizeof(*p); };
    return l(1, nullptr) * 10 + l('a', nullptr);
  }(0);
}

int main() {
  if (S<int>::argument(1) != 1 || S<int>::argument('a') != 1) return 1;
  if (call(S<int>::alias<int>()) != 1 || call(S<int>::alias<char>()) != 1) return 2;
  if (call(S<int>::variable<int>) != 1 || call(S<int>::variable<char>) != 1) return 3;
  if (S<int>::parameter_type(1) != 1 || S<int>::parameter_type('a') != 1) return 4;
  if (S<int>::value(1) != 1 || S<int>::value('a') != 1) return 5;
  if (returned<int>() != 11) return 6;
  if (clause(1) != 1 || clause('a') != 1) return 7;
  constexpr int right = __clang_major__ >= 20 ? 4 : 1;  // 4 is right
  if (body<int>() != 1 || body<char>() != right) return 8;
  if (nested<int>() != 10 + right) return 9;
  if (nested_return<int>() != 10 + right) return 10;
  if (nested_parameter<int>() != 10 + right) return 11;
  return 0;
}
