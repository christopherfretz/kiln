// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// kinds of mapping: a parameter as the object, a default argument, a
// constant, access, a fold, a nested instantiation, a negated concept-id.
// Clang 19 compares two constrained
// declarations and an atom names the parameter: a hard error.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang<22
//@ diag: 20:41 error "no type named 'x' in 'Z'"
//@ diag: 22:29 error "too few template arguments for concept 'Dx'"
//@ diag: 28:41 error "no type named 'x' in 'Z'"
//@ diag: 30:29 error "too few template arguments for concept 'Dx'"
//@ diag: 36:54 error "no type named 'nope' in 'Z'"
//@ diag: 45:54 error "no type named 'nope' in 'Z'"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_default_arg {
template<class A, class B = typename Z::x> concept Dx = AnyU<A>;
template<class T> int q(T, int);
template<class T> requires (Dx<T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_default_arg {
template<class A, class B = typename Z::x> concept Dx = AnyN<A>;
template<class T> int q(T, int);
template<class T> requires (Dx<T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_inst_error {
template<class T> struct Bad { using x = typename T::nope;
};
template<class T> int q(T, int);
template<class T> requires (NxU<Bad<Z>, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_inst_error {
template<class T> struct Bad { using x = typename T::nope;
};
template<class T> int q(T, int);
template<class T> requires (NxN<Bad<Z>, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
