// [temp.constr.atomic]/3: a generic lambda stands in the body of another one,
// and its exception specification, return type or parameter type holds a third
// whose constraint names its parameter `X`: 1 for int and 4 for char. An
// internal error at clang 19 compatibility
// (p3-rebuilt-lambda-limit-nested-body-*-neg.cpp, WP-6185). (WP-5697)
//@ std: c++20
//@ requires: clang>=22
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 crashes on this program
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N> struct C {
  char c[N];
};
template <class T> int exception() {
  return [](auto) {
    auto l = []<class X>(X) noexcept(sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1)) == 1) {};
    return (noexcept(l(1)) ? 1 : 4) * 10 + (noexcept(l('a')) ? 1 : 4);
  }(0);
}
template <class T> int returned() {
  return [](auto) {
    auto l = []<class X>(X) -> C<sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; };
    return (int)(sizeof(l(1)) * 10 + sizeof(l('a')));
  }(0);
}
template <class T> int parameter() {
  return [](auto) {
    auto l = []<class X>(X, C<sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](...) { return 1; }}(1))> *p) { return (int)sizeof(*p); };
    return l(1, nullptr) * 10 + l('a', nullptr);
  }(0);
}
int main() {
  if (exception<int>() != 14) return 1;
  if (returned<int>() != 14) return 2;
  if (parameter<int>() != 14) return 3;
  return 0;
}
