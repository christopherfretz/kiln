// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// kinds of mapping: a parameter as the object, a default argument, a
// constant, access, a fold, a nested instantiation, a negated concept-id.
// None of these is an error.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_concept_dep {
template<class T> int q(T, int);
template<class T> requires (NxU<T, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_concept_dep {
template<class T> int q(T, int);
template<class T> requires (NxN<T, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_concept_dep_both {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxU<T, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_concept_dep_both {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> requires Ok<T> int q(T, int);
template<class T> requires (Ok<T> && (NxN<T, T> || V<T>)) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_fold {
template<class... X> concept All = (AnyU<typename X::x> && ...);
template<class T> int q(T, int);
template<class T> requires (All<Z, Z> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_fold {
template<class... X> concept All = (AnyN<typename X::x> && ...);
template<class T> int q(T, int);
template<class T> requires (All<Z, Z> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_neg {
template<class T> int q(T, int);
template<class T> requires (!NxU<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_neg {
template<class T> int q(T, int);
template<class T> requires (!NxN<Z, T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_concept_dep::n != 1;
  bad += N_concept_dep::n != 1;
  bad += U_concept_dep_both::n != 1;
  bad += N_concept_dep_both::n != 1;
  bad += U_fold::n != 1;
  bad += N_fold::n != 1;
  bad += U_neg::n != 1;
  bad += N_neg::n != 1;
  return bad;
}
