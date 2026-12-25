// [temp.constr.atomic]/3: a generic lambda stands in the operand of `sizeof`
// or `noexcept` itself, so no closure in its declarator can leave that operand
// (spec/sema-lambda.md §9): the constraint of a lambda anywhere in its return
// type reads the outer lambda's argument for `X`. 1 where the constraint
// holds, 4 where it does not; kiln answered `1 1`, `4 4` or stopped with an
// internal error (WP-5697).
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
struct S3 {
  char c[3];
};

// The closure is the return type, and is called in the operand.
template <class T, class A> int generic() {
  return sizeof([]<class X>(X) -> decltype(Over{[](auto) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}) { return {}; }(A())(1));
}
template <class T, class A> int not_generic() {
  return sizeof([]<class X>(X) -> decltype(Over{[](int) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}) { return {}; }(A())(1));
}
template <class T, class A> bool in_noexcept() {
  return noexcept([]<class X>(X) noexcept -> decltype(Over{[](auto) noexcept requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}) { return {}; }(A())(1));
}
// The constraint stands in the body of a lambda in the return type.
template <class T, class A> int in_body() {
  return sizeof([]<class X>(X) -> C<[](auto) { return sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(S3())); }(0)> { return {}; }(A()));
}
// The same in the body of a generic lambda. At clang 19 compatibility kiln
// stopped with an internal error.
template <class T> int in_generic_body() {
  auto g = [](auto w) {
    return (int)sizeof(C<sizeof([]<class X>(X) -> C<[](auto) { return sizeof(Over{[]<class Q>(Q) requires (sizeof(X) == sizeof(T)) { return 'a'; }, [](...) { return 1; }}(S3())); }(0)> { return {}; }(w))>);
  };
  return g(1) * 10 + g('a');
}

int main() {
  if (generic<int, int>() != 1 || generic<int, char>() != 4) return 1;
  if (not_generic<int, int>() != 1 || not_generic<int, char>() != 4) return 2;
  if (!in_noexcept<int, int>() || in_noexcept<int, char>()) return 3;
  if (in_body<int, int>() != 1 || in_body<int, char>() != 4) return 4;
  if (in_generic_body<int>() != 14) return 5;
  return 0;
}
