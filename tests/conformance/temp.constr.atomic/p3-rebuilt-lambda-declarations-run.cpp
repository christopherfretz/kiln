// [temp.constr.atomic]/3: what a lambda in the declarator of a generic lambda
// declares in its body does not hide that its constraint names the outer
// parameter `X`: using-declarations, a using-enum-declaration, a label, and in
// `deep` an expression nested deeper than kiln looks (it then takes `X` as
// named). In `member`, the lambda with the using-declaration is inside the
// constraint. kiln read the inner argument for `X`, or stopped with an internal
// error (WP-5697).
//@ std: c++20
//@ expect: run
//@ exit: 0
//@ skip(clang): clang 22 crashes in code generation; clang 19 reads S<3> for X (each size is the other one) and rejects `member`
#define ZEROS +0 + 0 + 0 + 0 + 0 + 0 + 0 + 0 + 0 + 0
#define ZEROS100 ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS ZEROS
template <int N> struct S {
  char c[N];
  using next = S<N + 1>;
};
struct R1 {
  char c[10];
};
struct R2 {
  char c[20];
};
template <class... L> struct Over : L... {
  using L::operator()...;
};
template <class... L> Over(L...) -> Over<L...>;
template <int N, int M> concept Same = N == M;
namespace n {
enum E { e };
}
template <class T, int N> int using_declaration() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { using ::R1; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T, int N> int using_enumerator() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { using n::e; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T, int N> int using_enum() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { using enum n::E; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T, int N> int label() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { goto end; end:; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T, int N> int deep() {
  return sizeof([]<class X>(X *) -> decltype(Over{[]<class Q>(Q *) requires Same<sizeof(X), N> { int i = sizeof(Q) ZEROS100 ZEROS100 ZEROS100; (void)i; return R1(); }, [](const void *) { return R2(); }}((typename X::next *)nullptr)) { return {}; }((typename T::next *)nullptr));
}
template <class T> struct A {
  template <class U> static auto member(U u, int) -> decltype([]() requires(sizeof(U) == [] { using ::R1; return 1; }()) { return U(); }()) { return u; }
  template <class U> static int member(U, long) { return 5; }
};

int main() {
  if (using_declaration<S<1>, 2>() != 10)
    return 1;
  if (using_declaration<S<1>, 3>() != 20)
    return 2;
  if (using_enumerator<S<1>, 2>() != 10)
    return 3;
  if (using_enumerator<S<1>, 3>() != 20)
    return 4;
  if (using_enum<S<1>, 2>() != 10)
    return 5;
  if (using_enum<S<1>, 3>() != 20)
    return 6;
  if (label<S<1>, 2>() != 10)
    return 7;
  if (label<S<1>, 3>() != 20)
    return 8;
  if (A<int>::member('a', 0) != 97)
    return 9;
  if (A<int>::member(3, 0) != 5)
    return 10;
  if (deep<S<1>, 2>() != 10)
    return 11;
  if (deep<S<1>, 3>() != 20)
    return 12;
  return 0;
}
