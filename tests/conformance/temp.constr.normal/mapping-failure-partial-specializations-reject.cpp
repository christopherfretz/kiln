// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// partial specializations ([temp.spec.partial.order]/1).
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 42:33 note "while substituting into concept arguments here"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 50:33 note "while substituting into concept arguments here"
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 58:33 note "while substituting into concept arguments here"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 66:33 note "while substituting into concept arguments here"
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 73:33 note "while substituting into concept arguments here"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 80:33 note "while substituting into concept arguments here"
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 89:43 note "while substituting into concept arguments here"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 98:43 note "while substituting into concept arguments here"
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 107:43 note "while substituting into concept arguments here"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 116:43 note "while substituting into concept arguments here"
//@ diag: 38:59 error "no type named 'x' in 'Z'"
//@ diag: 124:43 note "while substituting into concept arguments here"
//@ diag: 124:66 error "class template partial specialization is not more specialized than the primary template [-Winvalid-partial-specialization]"
//@ diag: 38:121 error "no type named 'x' in 'Z'"
//@ diag: 132:43 note "while substituting into concept arguments here"
//@ diag: 132:66 error "class template partial specialization is not more specialized than the primary template [-Winvalid-partial-specialization]"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_class_partial {
template<class T, class U> struct S;
template<class T> struct S<T, int> {};
template<class T> requires (NxU<Z, T> || V<T>) struct S<T, int> {};
template<class W> auto p(int) -> decltype(S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_class_partial {
template<class T, class U> struct S;
template<class T> struct S<T, int> {};
template<class T> requires (NxN<Z, T> || V<T>) struct S<T, int> {};
template<class W> auto p(int) -> decltype(S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_var_partial {
template<class T, class U> constexpr int S = 0;
template<class T> constexpr int S<T, int> = 1;
template<class T> requires (NxU<Z, T> || V<T>) constexpr int S<T, int> = 2;
template<class W> auto p(int) -> decltype(S<W, int>, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_var_partial {
template<class T, class U> constexpr int S = 0;
template<class T> constexpr int S<T, int> = 1;
template<class T> requires (NxN<Z, T> || V<T>) constexpr int S<T, int> = 2;
template<class W> auto p(int) -> decltype(S<W, int>, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_partial_primary {
template<class T> struct S {};
template<class T> requires (NxU<Z, T> || V<T>) struct S<T> {};
template<class W> auto p(int) -> decltype(S<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_partial_primary {
template<class T> struct S {};
template<class T> requires (NxN<Z, T> || V<T>) struct S<T> {};
template<class W> auto p(int) -> decltype(S<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_class_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> struct S;
template<class T> requires Ok<T> struct S<T, int> {};
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) struct S<T, int> {};
template<class W> auto p(int) -> decltype(S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_class_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> struct S;
template<class T> requires Ok<T> struct S<T, int> {};
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) struct S<T, int> {};
template<class W> auto p(int) -> decltype(S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_var_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> constexpr int S = 0;
template<class T> requires Ok<T> constexpr int S<T, int> = 1;
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) constexpr int S<T, int> = 2;
template<class W> auto p(int) -> decltype(S<W, int>, 1) { return 1; }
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
namespace U_b_partial_primary {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> struct S {};
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) struct S<T> {};
template<class W> auto p(int) -> decltype(S<W>(), 1) { return 1; }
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
