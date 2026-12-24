// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// a constant that is missing or does not convert.
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ skip(clang): clang 22 crashes after its first error
//@ diag: 20:48 error "no member named 'x' in 'Z'"
//@ diag: 22:32 note "while substituting into concept arguments here"
//@ diag: 29:48 error "no member named 'x' in 'Z'"
//@ diag: 31:32 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_nttp_in {
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_nttp_in {
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
