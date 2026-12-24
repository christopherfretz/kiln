// [temp.constr.atomic]/3: the constraint of a lambda in a template holds a
// generic lambda (or an expansion statement) of its own, whose parameters
// are no level the constraint waits for: it is checked at once. Each form has
// a true constraint (K is 4) and a false one (K is 5), so one left unchecked
// and one always false both fail (WP-5697).
//@ std: c++26
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 19 and 22 crash on the forms in a function body and have no expansion statement
//@ skip(gcc): g++ 13 and 14 have no expansion statement; g++ 16.1 passes
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <class T> struct Box {};

// The generic lambda has a template parameter list, an `auto` parameter,
// another generic lambda inside, or a template template parameter.
template <class T, int K> int plain() {
  return Over{[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 1; }, [](long) { return 0; }}(1);
}
template <class T, int K> int with_auto() {
  return Over{[](int) requires ([](auto z) { return sizeof(z) == K; }(T())) { return 1; }, [](long) { return 0; }}(1);
}
template <class T, int K> int nested() {
  return Over{[](int) requires ([]<class Z>(Z) { return []<class W>(W, Z) { return sizeof(W) + sizeof(Z) == K + 1; }('a', T()); }(T())) { return 1; }, [](long) { return 0; }}(1);
}
template <class T, int K> int template_template() {
  return Over{[](int) requires ([]<template <class> class TT, class Z>(TT<Z> *) { return sizeof(Z) == K; }((Box<T> *)nullptr)) { return 1; }, [](long) { return 0; }}(1);
}
template <class T, int K> int expansion() {
  return Over{[](int) requires ([] {
                int r = 0;
                template for (constexpr auto x : {T(1), T(2)}) r += x + sizeof(x);
                return r == K + 7;
              }()) { return 1; },
              [](long) { return 0; }}(1);
}

// The same constraint outside a function body.
template <class T, int K> struct Member {
  static inline int v = Over{[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 1; }, [](long) { return 0; }}(1);
};
template <class T, int K> int variable = Over{[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 1; }, [](long) { return 0; }}(1);
template <class T, int K> constexpr bool callable = requires { [](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 1; }(1); };
template <class T, int K> constexpr bool convertible = requires { (int (*)(int))[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 1; }; };
template <class T, int K> auto signature() -> char (*)[sizeof(Over{[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 'a'; }, [](long) { return 1; }}(1))];
template <class T> struct Outer {
  template <class U, int K> static auto signature() -> char (*)[sizeof(Over{[](int) requires ([]<class Z>(Z) { return sizeof(Z) == K; }(T())) { return 'a'; }, [](long) { return 1; }}(1))];
};
static_assert(callable<int, 4> && !callable<int, 5>);
static_assert(convertible<int, 4> && !convertible<int, 5>);
static_assert(sizeof(*signature<int, 4>()) == 1 && sizeof(*signature<int, 5>()) == 4);
static_assert(sizeof(*Outer<int>::signature<char, 4>()) == 1 && sizeof(*Outer<int>::signature<char, 5>()) == 4);

int main() {
  if (plain<int, 4>() != 1 || plain<int, 5>() != 0) return 1;
  if (with_auto<int, 4>() != 1 || with_auto<int, 5>() != 0) return 2;
  if (nested<int, 4>() != 1 || nested<int, 5>() != 0) return 3;
  if (template_template<int, 4>() != 1 || template_template<int, 5>() != 0) return 4;
  if (expansion<int, 4>() != 1 || expansion<int, 5>() != 0) return 5;
  if (Member<int, 4>::v != 1 || Member<int, 5>::v != 0) return 6;
  if (variable<int, 4> != 1 || variable<int, 5> != 0) return 7;
  return 0;
}
