// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// members of a class template ([over.match.best.general]/2.6, [class.dtor]/4).
// None of these is an error.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_member_fn_template {
template<class O> struct M { template<class T> static int q(T, int);
template<class T> requires (NxU<O, T> || V<T>) static int q(T, int);
};
template<class W> auto p(int) -> decltype(M<Z>::q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member_fn_template {
template<class O> struct M { template<class T> static int q(T, int);
template<class T> requires (NxN<O, T> || V<T>) static int q(T, int);
};
template<class W> auto p(int) -> decltype(M<Z>::q(W{}, 1), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_member_fn_template::n != 1;
  bad += N_member_fn_template::n != 1;
  return bad;
}
