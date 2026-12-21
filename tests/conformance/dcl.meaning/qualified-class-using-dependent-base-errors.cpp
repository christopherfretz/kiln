// [dcl.meaning.general]/3, [class.mfct]/3: an out-of-line definition through a
// base or dependent-base using-declaration reports out-of-line mismatch (not a
// kind conflict), while an in-class member conflicting with `using typename`
// still reports a kind conflict (clang 22 notes the class; clang 19:
// qualified-class-using-dependent-base-errors-clang19.cpp; WP-5515).
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ std: c++20
//@ diag: 32:31 error "out-of-line definition of 'm' does not match any declaration in 'D<T>'"
//@ diag: 31:27 note "D defined here"
//@ diag: 36:32 error "out-of-line definition of 'm' does not match any declaration in 'D2<T>'"
//@ diag: 35:27 note "D2 defined here"
//@ diag: 39:40 error "out-of-line definition of 'm' does not match any declaration in 'DP<Bs...>'"
//@ diag: 38:31 note "DP defined here"
//@ diag: 43:34 error "out-of-line definition of 'm' does not match any declaration in 'PS<T *>'"
//@ diag: 42:27 note "PS defined here"
//@ diag: 52:40 error "out-of-line definition of 'm' does not match any declaration in 'Cur::Inner'"
//@ diag: 49:35 note "Inner defined here"
//@ diag: 56:10 error "out-of-line definition of 'x' does not match any declaration in 'DF'"
//@ diag: 55:8 note "DF defined here"
//@ diag: 57:10 error "out-of-line definition of 'ty' does not match any declaration in 'DF'"
//@ diag: 55:8 note "DF defined here"
//@ diag: 60:33 error "redefinition of 'm' as different kind of symbol"
//@ diag: 60:25 note "previous definition is here"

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
