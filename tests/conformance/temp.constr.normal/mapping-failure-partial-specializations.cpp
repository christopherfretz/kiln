// [temp.constr.normal]/1.4 (a parameter mapping with an invalid type):
// partial specializations ([temp.spec.partial.order]/1).
// None of these is an error.
//@ std: c++20
//@ expect: run
struct Y { static constexpr bool v = true; }; struct Z {};
template<class X> concept V = X::v;
template<class X> concept AnyU = true; template<class X> concept AnyN = sizeof(X*) > 0;
template<class A, class B> concept NxU = AnyU<typename A::x>; template<class A, class B> concept NxN = AnyN<typename A::x>;
namespace U_member_partial_primary {
template<class O> struct M { template<class T> struct S {};
template<class T> requires (NxU<O, T> || V<T>) struct S<T> {};
};
template<class W> auto p(int) -> decltype(typename M<Z>::template S<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member_partial_primary {
template<class O> struct M { template<class T> struct S {};
template<class T> requires (NxN<O, T> || V<T>) struct S<T> {};
};
template<class W> auto p(int) -> decltype(typename M<Z>::template S<W>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace U_member_class_partial {
template<class O> struct M { template<class T, class U> struct S {};
template<class T> struct S<T, int> {};
template<class T> requires (NxU<O, T> || V<T>) struct S<T, int> {};
};
template<class W> auto p(int) -> decltype(typename M<Z>::template S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
namespace N_member_class_partial {
template<class O> struct M { template<class T, class U> struct S {};
template<class T> struct S<T, int> {};
template<class T> requires (NxN<O, T> || V<T>) struct S<T, int> {};
};
template<class W> auto p(int) -> decltype(typename M<Z>::template S<W, int>(), 1) { return 1; }
template<class W> int p(long) { return 2; }
int n = p<Y>(0);
}
int main() {
  int bad = 0;
  bad += U_member_partial_primary::n != 1;
  bad += N_member_partial_primary::n != 1;
  bad += U_member_class_partial::n != 1;
  bad += N_member_class_partial::n != 1;
  return bad;
}
