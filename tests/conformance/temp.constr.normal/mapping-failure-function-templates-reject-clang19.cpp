// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// the choice between function templates ([temp.func.order]/6.4).
// Clang 19 compares two constrained
// declarations and an atom names the parameter: a hard error.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 15:109 error "no type named 'x' in 'Z'"
//@ diag: 19:43 note "while substituting into concept arguments here"
//@ diag: 15:109 error "no type named 'x' in 'Z'"
//@ diag: 27:43 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace N_b_fn {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_addr {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
