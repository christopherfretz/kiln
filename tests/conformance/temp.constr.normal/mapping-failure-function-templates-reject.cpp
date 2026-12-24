// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// the choice between function templates ([temp.func.order]/6.4).
// Clang 22 substitutes every concept argument when it
// checks or compares constraints: a hard error, never a substitution
// failure of the enclosing `p`, which would make the value 2.
//@ std: c++20
//@ expect: compile-fail
//@ requires: clang>=22
//@ args: -ferror-limit=0
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 60:33 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 67:33 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 73:33 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 79:33 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 86:41 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 93:41 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 100:33 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 107:33 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 115:43 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 123:43 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 131:43 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 139:43 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 146:32 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 153:32 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 159:39 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 167:39 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 175:39 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 181:39 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 188:33 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 195:33 note "while substituting into concept arguments here"
//@ diag: 57:59 error "no type named 'x' in 'Z'"
//@ diag: 203:43 note "while substituting into concept arguments here"
//@ diag: 57:121 error "no type named 'x' in 'Z'"
//@ diag: 211:43 note "while substituting into concept arguments here"
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_fn_template {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_fn_template_one {
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template_one {
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_fn_template_and {
template<class T> int q(T, int);
template<class T> requires (V<T> || NxU<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fn_template_and {
template<class T> int q(T, int);
template<class T> requires (V<T> || NxN<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_earlier_wins {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_earlier_wins {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_fn {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_fn {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_later_decides {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_b_later_decides {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<Z, T> || V<T>)) int q(T, long);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_unsat {
template<class T> int q(T, int);
template<class T> requires NxU<Z, T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_unsat {
template<class T> int q(T, int);
template<class T> requires NxN<Z, T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_in_concept {
template<class T> concept Outer = NxU<Z, T> || V<T>;
template<class T> int q(T, int);
template<Outer T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_in_concept {
template<class T> concept Outer = NxN<Z, T> || V<T>;
template<class T> int q(T, int);
template<Outer T> int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_concept_id {
template<class T> concept Outer = NxU<Z, T> || V<T>;
template<class W> auto p(int) -> decltype((Outer<W> ? throw 0 : 0), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_concept_id {
template<class T> concept Outer = NxN<Z, T> || V<T>;
template<class W> auto p(int) -> decltype((Outer<W> ? throw 0 : 0), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_addr_template {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_addr_template {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_b_addr {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(static_cast<int (*)(W, int)>(q), 1) { return 1; }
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
