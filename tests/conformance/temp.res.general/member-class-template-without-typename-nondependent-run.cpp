// [temp.res.general]/4, [temp.alias]/2: a class template named with an
// alias template-id that ignores its template parameter is a known class
// (`M<Always<Q>>` is `M<Y>`), so its member class template is a type
// without `typename`, unlike in member-class-template-without-typename-run.cpp.
// So are a member of the current instantiation and the size of a constant
// ([temp.dep.type]/1, [temp.dep.constexpr]).
//@ std: c++20
//@ expect: run
struct Y { char c[1]; using t = Y; static constexpr int n = 1; };
struct Z { char c[2]; };
template <class> using Always = Y;
template <class...> using Void = void;
template <class A, class> using First = A;
template <class T> using Id = T;
template <class T> struct S { using t = T; };
template <class T> T val();
template <class T> struct H {
  T t;
  constexpr H(T a) : t(a) {}
  constexpr int m() const { return 10 + sizeof(T); }
};
template <class O> constexpr int size = sizeof(O);
template <> constexpr int size<void> = 1;
template <class O> struct M {
  template <class T> struct G {
    T t;
    constexpr G(T a) : t(a) {}
    constexpr int m() const { return size<O> * 10 + sizeof(T); }
  };
  template <class T> requires(size<O> == 1) struct R {
    T t;
    constexpr R(T a) : t(a) {}
    constexpr int m() const { return size<O> * 10 + sizeof(T); }
  };
  template <class T> using A = H<T>;
};
template <int N> struct I : M<char[N]> {
  template <class T> struct G {
    constexpr G(T) {}
    constexpr int m() const { return N * 10 + sizeof(T); }
  };
};
template <class Q> constexpr int body() {
  int bad = 0;
  bad += M<Always<Q>>::G(Z{}).m() != 12;
  bad += M<Always<Q>>::G{Z{}}.m() != 12;
  bad += M<Always<Q>>::G<Z>(Z{}).m() != 12;
  bad += M<Always<Q>>::template G<Z>(Z{}).m() != 12;
  bad += M<Always<Q>>::R(Z{}).m() != 12;
  bad += M<Always<Q>>::A(Z{}).m() != 12;
  bad += M<Void<Q>>::G(Z{}).m() != 12;
  bad += M<First<Y, Q>>::G(Z{}).m() != 12;
  bad += M<typename Always<Q>::t>::G(Z{}).m() != 12;
  bad += I<Always<Q>::n>::G(Z{}).m() != 12;
  bad += M<S<Always<Q>>>::G(Z{}).m() != 12;
  bad += M<typename S<Always<Q>>::t>::G(Z{}).m() != 12;
  bad += M<Always<Id<Q>>>::G(Z{}).m() != 12;
  bad += M<Id<Always<Q>>>::G(Z{}).m() != 12;
  bad += I<sizeof(Always<Q>)>::G(Z{}).m() != 12;
  using A = Always<Q>;
  bad += M<A>::G(Z{}).m() != 12;
  return bad;
}
template <int N> constexpr int constant() { return I<sizeof(N)>::G(Z{}).m(); }
template <class O> struct Own {
  using t = Y;
  static constexpr int n = 1;
  static constexpr int f() {
    return M<typename Own<O>::t>::G(Z{}).m() + M<t>::G(Z{}).m() + I<Own<O>::n>::G(Z{}).m() +
           M<Own<Y>>::G(Z{}).m();
  }
};
// The own class with a base that is known, and with its own member.
struct K : M<Y> {};
template <class O> struct B1 : M<Y> { static constexpr int f() { return B1<O>::G(Z{}).m(); } };
template <class O> struct B2 : M<Always<O>> { static constexpr int f() { return B2<O>::R(Z{}).m(); } };
template <class O> struct B3 : K { static constexpr int f() { return B3<O>::R(Z{}).m(); } };
template <class O> struct B4 : M<O> {
  template <class T> struct G { constexpr G(T) {} constexpr int m() const { return 7; } };
  static constexpr int f() { return B4<O>::G(Z{}).m(); }
};
template <class Q> struct Other {
  static constexpr int f() { return M<Always<Q>>::G(Z{}).m(); }
};
// With a fallback: the first overload is viable.
template <class Q> constexpr auto dt(int) -> decltype(M<Always<Q>>::G(Q{}), 1) { return 1; }
template <class Q> constexpr int dt(...) { return 2; }
template <class Q> requires requires { M<Always<Q>>::G(Q{}); } constexpr int rq(int) { return 1; }
template <class Q> constexpr int rq(...) { return 2; }
template <class Q> concept C = requires { M<Always<Q>>::G(Q{}); };
static_assert(dt<Z>(0) == 1 && rq<Z>(0) == 1 && C<Z>);
int main() {
  auto generic = [](auto q) { return M<Always<decltype(q)>>::G(Z{}).m(); };
  auto templ = []<class Q>(Q) { return M<Always<Q>>::G(Z{}).m(); };
  if (body<Z>() != 0) return 1;
  if (Other<Z>::f() != 12 || generic(Z{}) != 12 || templ(Z{}) != 12) return 2;
  if (constant<3>() != int(sizeof(int)) * 10 + 2) return 3;
  if (Own<Z>::f() != 48) return 4;
  if (B1<Z>::f() != 12 || B2<Z>::f() != 12 || B3<Z>::f() != 12 || B4<Z>::f() != 7) return 5;
  return 0;
}
