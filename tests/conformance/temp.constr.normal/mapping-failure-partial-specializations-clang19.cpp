// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// partial specializations ([temp.spec.partial.order]/1).
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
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
namespace U_b_var_partial {
template<class T> concept Ok = sizeof(T) > 0;
template<class T, class U> constexpr int S = 0;
template<class T> requires Ok<T> constexpr int S<T, int> = 1;
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) constexpr int S<T, int> = 2;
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
int main() {
  int bad = 0;
  bad += U_class_partial::n != 1;
  bad += N_class_partial::n != 1;
  bad += U_var_partial::n != 1;
  bad += N_var_partial::n != 1;
  bad += U_partial_primary::n != 1;
  bad += N_partial_primary::n != 1;
  bad += U_b_class_partial::n != 1;
  bad += U_b_var_partial::n != 1;
  bad += U_b_partial_primary::n != 1;
  return bad;
}
