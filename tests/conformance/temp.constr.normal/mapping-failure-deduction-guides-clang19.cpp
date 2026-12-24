// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// deduction guides ([over.match.class.deduct]).
// Clang 19 forms no normal form here,
// or no atom of it names the parameter: the value is 1, never 2.
//@ std: c++20
//@ expect: run
//@ requires: clang<22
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
namespace U_b_guide {
template<class T> concept Ok = sizeof(T) > 0;
template<class T> struct G { G(T, int) requires Ok<T>;
};
template<class T> requires (Ok<T> && (NxU<Z, T> || V<T>)) G(T, int) -> G<T>;
template<class W> auto p(int) -> decltype(G{W{}, 1}, 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_guide::n != 1;
  bad += N_guide::n != 1;
  bad += U_guide_guide::n != 1;
  bad += N_guide_guide::n != 1;
  bad += U_guide_alias::n != 1;
  bad += U_b_guide::n != 1;
  return bad;
}
