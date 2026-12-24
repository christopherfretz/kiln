// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// a constant that is missing or does not convert.
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_nttp_in {
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_nttp_in {
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<Z, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_nttp_conv {
struct NC { static constexpr Z x{};
};
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<NC, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_nttp_conv {
struct NC { static constexpr Z x{};
};
template<int I> concept Pos = I >= 0;
template<class A, class B> concept Ix = Pos<A::x>;
template<class T> int q(T, int);
template<class T> requires (Ix<NC, T> || V<T>) int q(T, int);
template<class W> auto p(int) -> decltype(q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_nttp_in::n != 1;
  bad += N_nttp_in::n != 1;
  bad += U_nttp_conv::n != 1;
  bad += N_nttp_conv::n != 1;
  return bad;
}
