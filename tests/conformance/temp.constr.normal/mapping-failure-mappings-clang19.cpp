// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// kinds of mapping: a parameter as the object, a default argument, a
// constant, access, a fold, a nested instantiation, a negated concept-id.
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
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
int main() {
  int bad = 0;
  bad += U_access::n != 1;
  bad += N_access::n != 1;
  bad += U_nested_type_ref::n != 1;
  bad += N_nested_type_ref::n != 1;
  return bad;
}
