// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// deduction guides ([over.match.class.deduct]).
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 28:59 error "no type named 'x' in 'Z'"
//@ diag: 32:33 note "while substituting into concept arguments here"
//@ diag: 28:121 error "no type named 'x' in 'Z'"
//@ diag: 40:33 note "while substituting into concept arguments here"
//@ diag: 28:59 error "no type named 'x' in 'Z'"
//@ diag: 49:33 note "while substituting into concept arguments here"
//@ diag: 28:121 error "no type named 'x' in 'Z'"
//@ diag: 58:33 note "while substituting into concept arguments here"
//@ diag: 28:59 error "no type named 'x' in 'Z'"
//@ diag: 66:33 note "while substituting into concept arguments here"
//@ diag: 28:121 error "no type named 'x' in 'Z'"
//@ diag: 75:33 note "while substituting into concept arguments here"
//@ diag: 28:59 error "no type named 'x' in 'Z'"
//@ diag: 85:43 note "while substituting into concept arguments here"
//@ diag: 28:121 error "no type named 'x' in 'Z'"
//@ diag: 94:43 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_guide {
template<class T> struct G { G(T, int);
};
template<class T> requires (NxU<Z, T> || V<T>) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_guide {
template<class T> struct G { G(T, int);
};
template<class T> requires (NxN<Z, T> || V<T>) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_guide_guide {
template<class T> struct G { G(T, long);
};
template<class T> G(T, int) -> G<T>;
template<class T> requires (NxU<Z, T> || V<T>) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_guide_guide {
template<class T> struct G { G(T, long);
};
template<class T> G(T, int) -> G<T>;
template<class T> requires (NxN<Z, T> || V<T>) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_guide_alias {
template<class T> struct G { G(T, int);
};
template<class T> requires (NxU<Z, T> || V<T>) G(T, int) -> G<T>;
template<class T> using A = G<T>;
template<class W> auto p(int) -> decltype(A{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_guide_alias {
template<class T> struct G { G(T, int);
};
template<class T> requires (NxN<Z, T> || V<T>) G(T, int) -> G<T>;
template<class T> using A = G<T>;
template<class W> auto p(int) -> decltype(A{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_guide {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct G { G(T, int) requires Ok<T>;
};
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_guide {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct G { G(T, int) requires Ok<T>;
};
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
