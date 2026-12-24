// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// deduction guides ([over.match.class.deduct]).
// Clang 19 compares two constrained
// declarations and an atom names the parameter: a hard error.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 13:109 error "no type named 'x' in 'Z'"
//@ diag: 17:33 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace N_guide_alias {
template<class T> struct G { G(T, int);
};
template<class T> requires (NxN<Z, T> || V<T>) G(T, int) -> G<T>;
template<class T> using A = G<T>;
template<class W> auto p(int) -> decltype(A{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
