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

int main() {
  if (S<int>::argument(1) != 1 || S<int>::argument('a') != 1) return 1;
  if (call(S<int>::alias<int>()) != 1 || call(S<int>::alias<char>()) != 1) return 2;
  if (call(S<int>::variable<int>) != 1 || call(S<int>::variable<char>) != 1) return 3;
  if (S<int>::parameter_type(1) != 1 || S<int>::parameter_type('a') != 1) return 4;
  if (S<int>::value(1) != 1 || S<int>::value('a') != 1) return 5;
  if (returned<int>() != 11) return 6;
  return 0;
}
