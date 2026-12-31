// [temp.inst]/11: a later real call can use the same default. It
// must not replace the cast's diagnostic with one at the later call.
//@ expect: compile-fail
//@ std: c++20
//@ skip(clang): clang delays the cast and diagnoses at the later call
//@ diag: 10:48 error "invalid application of 'sizeof' to an incomplete type 'P'"
//@ diag: 11:55 note "in instantiation of function template specialization 'bad<P>' requested here"
//@ diag: 12:34 note "in instantiation of default function argument expression for 'A<P>' required here"
struct P;
template<class T> constexpr int bad() { return sizeof(T); }
template<class T> struct A { constexpr A(int, int n = bad<T>()) {} };
template<int N> void f() { (void)A<P>(N); }
void use() { A<P> a(1); }
