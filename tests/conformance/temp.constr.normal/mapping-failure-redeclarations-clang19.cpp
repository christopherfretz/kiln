// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// declarations compared by their constraints ([temp.over.link]/6).
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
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
int main() {
  int bad = 0;
  bad += U_redecl::n != 1;
  bad += N_redecl::n != 1;
  bad += U_friend::n != 1;
  bad += N_friend::n != 1;
  return bad;
}
