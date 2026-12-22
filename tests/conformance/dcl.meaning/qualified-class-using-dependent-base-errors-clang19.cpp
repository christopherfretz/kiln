// Clang 19 twin of qualified-class-using-dependent-base-errors.cpp (clang 19
// omits the `defined here` note on out-of-line member mismatches and prints
// partial specialization parameters canonically; WP-5515).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ std: c++20
//@ diag: 23:31 error "out-of-line definition of 'm' does not match any declaration in 'D<T>'"
//@ diag: 27:32 error "out-of-line definition of 'm' does not match any declaration in 'D2<T>'"
//@ diag: 30:40 error "out-of-line definition of 'm' does not match any declaration in 'DP<Bs...>'"
//@ diag: 34:34 error "out-of-line definition of 'm' does not match any declaration in 'PS<type-parameter-0-0 *>'"
//@ diag: 43:40 error "out-of-line definition of 'm' does not match any declaration in 'Cur::Inner'"
//@ diag: 47:10 error "out-of-line definition of 'x' does not match any declaration in 'DF'"
//@ diag: 48:10 error "out-of-line definition of 'ty' does not match any declaration in 'DF'"
//@ diag: 51:33 error "redefinition of 'm' as different kind of symbol"
//@ diag: 51:25 note "previous definition is here"

template <class T> struct B {
  void m();
  using ty = int;
};
template <class T> struct D : B<T> { using B<T>::m; };
template <class T> void D<T>::m() {}

template <class T> struct B2 { using m = int; };
template <class T> struct D2 : B2<T> { using typename B2<T>::m; };
template <class T> void D2<T>::m() {}

template <class... Bs> struct DP : Bs... { using Bs::m...; };
template <class... Bs> void DP<Bs...>::m() {}

template <class T> struct PS;
template <class T> struct PS<T *> : B<T> { using B<T>::m; };
template <class T> void PS<T *>::m() {}

template <class T> struct Cur {
  void m();
  struct Inner;
};
template <class T> struct Cur<T>::Inner : Cur<T> {
  using Cur<T>::m;
};
template <class T> void Cur<T>::Inner::m() {}

struct BF { int x; using ty = int; };
struct DF : BF { using BF::x; using BF::ty; };
void DF::x() {}
void DF::ty() {}

template <class T> struct InClassType : B2<T> {
  using typename B2<T>::m; void m();
};
