// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// declarations compared by their constraints ([temp.over.link]/6).
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 20:59 error "no type named 'x' in 'Z'"
//@ diag: 22:33 note "while substituting into concept arguments here"
//@ diag: 20:121 error "no type named 'x' in 'Z'"
//@ diag: 29:33 note "while substituting into concept arguments here"
//@ diag: 20:59 error "no type named 'x' in 'Z'"
//@ diag: 36:33 note "while substituting into concept arguments here"
//@ diag: 20:121 error "no type named 'x' in 'Z'"
//@ diag: 44:33 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_redecl {
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_redecl {
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_friend {
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class U> struct F { template<class T> requires (NxU<Z, T> || V<T>) friend int q(T, int);
};
template<class W> auto p(int) -> decltype((F<W>(), q(W{}, 1)), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_friend {
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class U> struct F { template<class T> requires (NxN<Z, T> || V<T>) friend int q(T, int);
};
template<class W> auto p(int) -> decltype((F<W>(), q(W{}, 1)), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
