// [dcl.constexpr]/1: a non-dependent friend function template
// specialization of a class template (`friend constexpr void f<>(int);`) is
// compared with the template's `constexpr` when the class is instantiated
// (kiln; GCC 16 and clang 19/22 do not compare a friend specialization's
// specifier at all). WP-3846.
//@ expect: compile-fail
//@ strict-diags
//@ args: -std=c++20
//@ skip(clang): clang 19/22 do not compare a friend template specialization's constexpr specifier
//@ skip(gcc): GCC 16 does not compare a friend template specialization's constexpr specifier in a class template
//@ diag: 16:25 error "constexpr declaration of 'f' follows non-constexpr declaration"
//@ diag: 18:9 note "in instantiation of template class 'A<char>' requested here"
//@ diag: 14:28 note "previous declaration is here"
template <typename T> void f(T);
template <class T> class A {
  friend constexpr void f<>(int);
};
A<char> a;
