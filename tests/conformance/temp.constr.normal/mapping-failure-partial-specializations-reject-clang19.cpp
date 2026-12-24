// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// partial specializations ([temp.spec.partial.order]/1).
// Clang 19 compares two constrained
// declarations and an atom names the parameter: a hard error.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 18:109 error "no type named 'x' in 'Z'"
//@ diag: 23:43 note "while substituting into concept arguments here"
//@ diag: 18:109 error "no type named 'x' in 'Z'"
//@ diag: 32:43 note "while substituting into concept arguments here"
//@ diag: 18:109 error "no type named 'x' in 'Z'"
//@ diag: 40:43 note "while substituting into concept arguments here"
//@ diag: 40:66 error "class template partial specialization is not more specialized than the primary template [-Winvalid-partial-specialization]"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace N_b_class_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> struct S;
template<class T> requires Ok<T> struct S<T, int> {};
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) struct S<T, int> {};
template<class W> auto p(int) -> decltype(S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_var_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> constexpr int S = 0;
template<class T> requires Ok<T> constexpr int S<T, int> = 1;
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) constexpr int S<T, int> = 2;
template<class W> auto p(int) -> decltype(S<W, int>, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_partial_primary {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> struct S {};
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) struct S<T> {};
template<class W> auto p(int) -> decltype(S<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
