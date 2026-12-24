// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// kinds of mapping: a parameter as the object, a default argument, a
// constant, access, a fold, a nested instantiation, a negated concept-id.
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 29:41 error "no type named 'x' in 'Z'"
//@ diag: 31:29 error "too few template arguments for concept 'Dx'"
//@ diag: 37:41 error "no type named 'x' in 'Z'"
//@ diag: 39:29 error "too few template arguments for concept 'Dx'"
//@ diag: 27:59 error "'x' is a private member of 'PvU'"
//@ diag: 48:33 note "while substituting into concept arguments here"
//@ diag: 27:121 error "'x' is a private member of 'PvN'"
//@ diag: 57:33 note "while substituting into concept arguments here"
//@ diag: 63 error "cannot form a reference to 'void'"
//@ diag: 65:32 note "while substituting into concept arguments here"
//@ diag: 71 error "cannot form a reference to 'void'"
//@ diag: 73:32 note "while substituting into concept arguments here"
//@ diag: 79:54 error "no type named 'nope' in 'Z'"
//@ diag: 88:54 error "no type named 'nope' in 'Z'"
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
class PvU { using x = int;
};
namespace U_access {
template<class T> int q(T, int);
template<class T> requires (NxU<PvU, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
class PvN { using x = int;
};
namespace N_access {
template<class T> int q(T, int);
template<class T> requires (NxN<PvN, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_nested_type_ref {
template<class A, class B> concept Rx = AnyU<A&>;
template<class T> int q(T, int);
template<class T> requires (Rx<void, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_nested_type_ref {
template<class A, class B> concept Rx = AnyN<A&>;
template<class T> int q(T, int);
template<class T> requires (Rx<void, T> || V<T>) int q(T, int);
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
