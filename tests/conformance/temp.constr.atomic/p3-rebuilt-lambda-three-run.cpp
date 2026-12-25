// [temp.constr.atomic]/3: three nested lambdas, each in the declarator of the
// one around it. The constraint of the innermost names the middle one's
// parameter `Y` and nothing of the outer one's; the middle one's operator must
// not be instantiated while the level of `X` is open, or the constraint is
// left unchecked (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on this program
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N> struct C {
  char c[N];
};
// The innermost lambda is generic, or not; the argument of the middle one
// depends on `X`, or not. 1 where the constraint holds, 4 where it does not.
template <class T, class A> int plain() {
  return sizeof([]<class X>(X) -> C<sizeof([]<class Y>(Y) -> C<sizeof(Over{[](int) requires (sizeof(Y) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; }(X()))> { return {}; }(A()));
}
template <class T, class A> int generic() {
  return sizeof([]<class X>(X) -> C<sizeof([]<class Y>(Y) -> C<sizeof(Over{[](auto) requires (sizeof(Y) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; }(X()))> { return {}; }(A()));
}
template <class T> int known() {
  return sizeof([]<class X>(X) -> C<sizeof([]<class Y>(Y) -> C<sizeof(Over{[](int) requires (sizeof(Y) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; }(1))> { return {}; }(T()));
}
template <class T, class A> bool in_noexcept() {
  return noexcept([]<class X>(X) noexcept(noexcept([]<class Y>(Y) noexcept(sizeof(Over{[](int) requires (sizeof(Y) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1)) == 1) {}(X()))) {}(A()));
}
template <class T> using alias = decltype([]<class X>(X) -> C<sizeof([]<class Y>(Y) -> C<sizeof(Over{[](int) requires (sizeof(Y) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(1))> { return {}; }(X()))> { return {}; });

int main() {
  if (plain<int, int>() != 1 || plain<int, char>() != 4) return 1;
  if (generic<int, int>() != 1 || generic<int, char>() != 4) return 2;
  if (known<int>() != 1 || known<char>() != 4) return 3;
  if (!in_noexcept<int, int>() || in_noexcept<int, char>()) return 4;
  if (sizeof(alias<int>()(1)) != 1 || sizeof(alias<int>()('a')) != 4) return 5;
  return 0;
}
