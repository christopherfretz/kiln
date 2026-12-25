// nothrow-trait-held-error.cpp: what is no error of the computation holds
// nothing, and an answer that is known is there at the definition: a
// partial specialization may use it ([temp.spec.partial.general]/9). A
// warning met after a held error is held with it and given once, by the
// use that repeats the computation (WP-5832).
//@ std: c++20
//@ expect: compile-ok
//@ strict-diags
//@ args: -Wall
//@ skip(clang): clang diagnoses the error at the template's definition
//@ diag: 71:25 warning "implicit conversion from 'int' to 'unsigned char' changes value from 301 to 45"
//@ diag: 70:36 note "in instantiation of default member initializer 'Warned<Later2, Old>::k' requested here"
//@ diag: 75:32 note "in evaluation of exception specification for 'Warned<Later2, Old>::Warned' needed here"
//@ diag: 78:3 note "in evaluation of exception specification for 'W::W' needed here"
//@ diag: 72:14 warning "'old' is deprecated: x"
//@ diag: 70:36 note "in instantiation of default member initializer 'Warned<Later2, Old>::m' requested here"
//@ diag: 68:16 note "'old' has been explicitly marked deprecated here"
//@ diag: 73:14 warning "'old' is deprecated: x"
//@ diag: 70:36 note "in instantiation of default member initializer 'Warned<Later2, Old>::n' requested here"
//@ diag: 68:16 note "'old' has been explicitly marked deprecated here"
struct No {};
template <class T, bool B> struct S { static constexpr int v = 1; };

// A requirement that is not satisfied is an answer.
template <class U> struct Requires { Requires() noexcept(!requires { typename U::type; }) {} };
struct A { Requires<No> r; };
template <class T> struct S<T *, __is_nothrow_constructible(A)> { static constexpr int v = 2; };
static_assert(S<int *, true>::v == 2);

// So is an overload that substitution removes.
template <class U> constexpr bool g(typename U::type *) { return false; }
template <class U> constexpr bool g(...) { return true; }
template <class U> struct Overload { Overload() noexcept(g<U>(nullptr)) {} };
struct B { Overload<No> o; };
template <class T> struct S<T &, __is_nothrow_constructible(B)> { static constexpr int v = 3; };
static_assert(S<int &, true>::v == 3);

// The destructor of an array's elements ([except.spec]/6.2).
struct Dtor { ~Dtor(); };
struct Holder { Dtor d; };
using Array = Holder[2];
template <class T> constexpr bool q = noexcept(Array{});
static_assert(q<int>);
template <class T> concept C = noexcept(Array{});
static_assert(C<int>);

// A comparison whose specification rests on a held error is computed again.
struct Later;
template <class U> struct E1 {
  U *p;
  friend bool operator==(const E1 &, const E1 &) noexcept(sizeof(U) == 4) { return true; }
};
struct E {
  E1<Later> d;
  friend bool operator==(const E &, const E &) = default;
};
extern const E e;
template <class U> struct V { V() noexcept(noexcept(*(const U *)0 == *(const U *)0)) {} };
struct Z { V<E> v; };
template <class T> int f() { return __is_nothrow_constructible(Z); }
struct Later { int i; };
static_assert(noexcept(e == e));
static_assert(noexcept(Z()));

// The warning of `k` comes after the held error of its operand, those of `m`
// and `n` in initializers that are not reached any more.
struct Later2;
struct Old { [[deprecated("x")]] static constexpr int old = 1; };
template <class U> struct Q { Q() noexcept(sizeof(U) == 4) {} };
template <class U, class O> struct Warned {
  unsigned char k = 300 + noexcept(Q<U>());
  int m = O::old + noexcept(Q<U>());
  int n = O::old;
};
struct W { Warned<Later2, Old> w; };
template <class T> int g() { return __is_nothrow_constructible(W); }
struct Later2 { int i; };
W w;
