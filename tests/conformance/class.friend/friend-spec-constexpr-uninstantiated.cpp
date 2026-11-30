// [dcl.constexpr]/1, [temp.inst]/4: a friend function template
// specialization in a class template (`friend constexpr void f<>(int);`)
// declares the specialization only when the class is instantiated, so a
// class template that is never instantiated does not compare its
// `constexpr` with the template's (clang 19/22 and GCC accept). An
// instantiation does compare it (friend-constexpr-redecl-dependent.cpp).
// Reduced from GCC g++.dg/cpp0x/constexpr-friend-2.C. WP-3846.
//@ args: -std=c++20
//@ strict-diags
template <typename T> void f(T);
template <class T> class A {
  friend constexpr void f<>(int);
  friend consteval void f<long>(long);
  friend constexpr void f<T>(T);
};
int main() {}
