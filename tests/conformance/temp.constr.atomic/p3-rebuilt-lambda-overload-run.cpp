// [temp.func.order]/6.2.2, [temp.constr.atomic]/3: two generic lambdas in one
// overload set, of which only one names the template parameter `X` of the
// lambda around both. What is built for each has the same template parameters,
// so the constraints order them: the constrained one is chosen where its
// constraint holds (X is int), the other one where it does not (X is char)
// (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 find no viable overload
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class Q> concept Any = true;
template <class Q, class X, bool B> concept Fits = B && sizeof(Q) + sizeof(X) > 0;
template <class D> int call(D d) { return (int)d(0); }

// 1 where the constraint holds, 4 where it does not.
template <class T> struct Member {
  template <class X, int D = (int)sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0))> static int value(X) { return D; }
};
template <class T> int trailing() {
  return sizeof([]<class X>(X) -> decltype(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0)) { return {}; }(T()));
}
template <class T> int closure() {
  return call([]<class X>(X) -> decltype(Over{[]<class Q>(Q) { return 4; }, [](auto) requires (sizeof(X) == 4) { return 1; }}) { return {}; }(T()));
}
template <class T> int argument() {
  return []<class X, class D = decltype(Over{[]<Any Q>(Q) requires (sizeof(X) == 4) { return 1; }, []<Any Q>(Q) { return 4; }})>(X) { return call(D()); }(T());
}
template <class T> int exception() {
  return noexcept([]<class X>(X) noexcept(sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0)) == 1) {}(T())) ? 1 : 4;
}
template <class T> int body() {
  return []<class X>(X) { return (int)sizeof(Over{[](auto) requires (sizeof(X) == 4) { return 'a'; }, [](auto) { return 1; }}(0)); }(T());
}
template <class T> auto variable = []<class X>(X) -> decltype(Over{[](auto) requires (sizeof(X) == 4) { return 1; }, [](auto) { return 4; }}) { return {}; };
// The two overloads apart: one in the head, one in the declarator.
template <class T> int apart() {
  return []<class X, class D = decltype([](auto) { return 4; })>(X) -> decltype(call(Over<D, decltype([](auto) requires (sizeof(X) == 4) { return 1; })>())) {
    return call(Over<D, decltype([](auto) requires (sizeof(X) == 4) { return 1; })>());
  }(T());
}
// The third is more constrained than the second: 2 where both hold.
template <class T> int three() {
  return call([]<class X>(X) -> decltype(Over{[](auto) { return 4; }, []<class Q>(Q) requires Fits<Q, X, (sizeof(X) == 4)> { return 1; }, []<class Q>(Q) requires (Fits<Q, X, (sizeof(X) == 4)> && Any<Q>) { return 2; }}) { return {}; }(T()));
}

int main() {
  if (Member<int>::value(1) != 1 || Member<int>::value('a') != 4) return 1;
  if (trailing<int>() != 1 || trailing<char>() != 4) return 2;
  if (closure<int>() != 1 || closure<char>() != 4) return 3;
  if (argument<int>() != 1 || argument<char>() != 4) return 4;
  if (exception<int>() != 1 || exception<char>() != 4) return 5;
  if (body<int>() != 1 || body<char>() != 4) return 6;
  if (call(variable<int>(1)) != 1 || call(variable<int>('a')) != 4) return 7;
  if (apart<int>() != 1 || apart<char>() != 4) return 8;
  if (three<int>() != 2 || three<char>() != 4) return 9;
  return 0;
}
