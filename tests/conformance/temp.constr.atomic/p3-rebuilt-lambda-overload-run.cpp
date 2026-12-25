// [temp.func.order]/6.2.2, [temp.constr.atomic]/3: two generic lambdas in one
// overload set, of which only one names the template parameter `X` of the
// lambda around both. What is built for each has the same template parameters,
// so the constraints order them: the constrained one is chosen where its
// constraint holds (X is int), the other one where it does not (X is char)
// (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on this program
template <int N> struct Size {
  char c[N];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class Q> concept Any = true;
template <class Q, class X, bool B> concept Fits = B && sizeof(Q) + sizeof(X) > 0;
// 1 where the constraint holds, 4 where it does not.
template <class T> int trailing() {
  return sizeof([]<class X>(X) -> Size<sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0))> { return {}; }(T()));
}
template <class T> int exception() {
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0)) == 1) {}(T())) ? 1 : 4;
}
template <class T> int body() {
  return []<class X>(X) { return (int)sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0)); }(T());
}
// The third is more constrained than the second: 2 where both hold.
template <class T> int three() {
  return sizeof([]<class X>(X) -> Size<sizeof(Over{[](auto) { return Size<4>(); }, []<class Q>(Q) requires Fits<Q, X, (sizeof(X) == 4)> { return Size<1>(); }, []<class Q>(Q) requires (Fits<Q, X, (sizeof(X) == 4)> && Any<Q>) { return Size<2>(); }}(0))> { return {}; }(T()));
}
// Two lambdas that do not name `X`, only one constrained, beside one that does.
template <class T> int beside() {
  return sizeof([]<class X>(X) -> Size<sizeof(Over{[](auto) { return Size<4>(); }, []<Any Q>(Q) { return Size<3>(); }, []<Any Q>(Q) requires (sizeof(X) == 4) { return Size<1>(); }}(0))> { return {}; }(T()));
}

int main() {
  if (trailing<int>() != 1 || trailing<char>() != 4) return 1;
  if (exception<int>() != 1 || exception<char>() != 4) return 2;
  if (body<int>() != 1 || body<char>() != 4) return 3;
  if (three<int>() != 2 || three<char>() != 4) return 4;
  if (beside<int>() != 1 || beside<char>() != 3) return 5;
  return 0;
}
