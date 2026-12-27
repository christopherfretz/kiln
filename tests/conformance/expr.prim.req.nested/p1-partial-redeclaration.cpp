// [temp.over.link]/6, [temp.expl.spec], [namespace.udecl]/14: the nested
// requirement in the head of a member template is substituted when the class
// is, so a declaration that spells the argument of the class out matches it,
// also when the left operand alone decides (WP-5771).
//@ expect: compile-ok
//@ std: c++20
//@ skip(clang): clang 19 does not accept it
struct X {};
template <bool> struct B {};

// The requires-clause of the head.
template <class T> struct F {
  template <class U> requires (requires { requires sizeof(T) == 1 && sizeof(U) == 4; })
  static constexpr int g(U) { return 1; }
  template <class U> requires (requires { requires sizeof(T) == 1 || sizeof(U) == 4; })
  static constexpr int decided(U) { return 1; }
};
template <> template <class U> requires (requires { requires sizeof(X) == 1 && sizeof(U) == 4; })
constexpr int F<X>::g(U) { return 2; }
template <> template <class U> requires (requires { requires sizeof(X) == 1 || sizeof(U) == 4; })
constexpr int F<X>::decided(U) { return 2; }
static_assert(F<X>::g(1) == 2 && F<X>::decided(1) == 2);

// The type of a template parameter.
template <class T> struct N {
  template <class U, B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> *p = nullptr>
  struct S { static constexpr int v = 1; };
};
template <> template <class U, B<requires { requires sizeof(X) == 1 && sizeof(U) == 4; }> *p>
struct N<X>::S { static constexpr int v = 2; };
static_assert(N<X>::S<int>::v == 2);

// Hidden by the member of the derived class: the requires-clause, a parameter.
template <class T> struct Base {
  template <class U> requires (requires { requires sizeof(T) == 1 && sizeof(U) == 4; })
  constexpr int f(U) { return 1; }
  template <class U> constexpr int f(U, B<requires { requires sizeof(T) == 1 && sizeof(U) == 4; }> *) { return 1; }
};
struct D : Base<X> {
  using Base<X>::f;
  template <class U> requires (requires { requires sizeof(X) == 1 && sizeof(U) == 4; })
  constexpr int f(U) { return 2; }
  template <class U> constexpr int f(U, B<requires { requires sizeof(X) == 1 && sizeof(U) == 4; }> *) { return 2; }
};
static_assert(D().f(1) == 2 && D().f(1, nullptr) == 2);
