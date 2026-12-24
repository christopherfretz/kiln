// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// no constraint is checked: the wrong number of arguments, a failed
// deduction, a non-template that wins, no call at all.
// None of these is an error.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_arity {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_arity {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_deduction_fails {
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T*, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_deduction_fails {
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T*, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_conversion_fails {
struct N {};
template<class T> int q(T, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, N);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_conversion_fails {
struct N {};
template<class T> int q(T, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, N);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_nontemplate_wins {
int q(Y, int);
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_nontemplate_wins {
int q(Y, int);
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_unused {
template<class T> requires (NxU<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(0, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_unused {
template<class T> requires (NxN<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(0, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_arity::n != 1;
  bad += N_arity::n != 1;
  bad += U_deduction_fails::n != 1;
  bad += N_deduction_fails::n != 1;
  bad += U_conversion_fails::n != 1;
  bad += N_conversion_fails::n != 1;
  bad += U_nontemplate_wins::n != 1;
  bad += N_nontemplate_wins::n != 1;
  bad += U_unused::n != 1;
  bad += N_unused::n != 1;
  return bad;
}
