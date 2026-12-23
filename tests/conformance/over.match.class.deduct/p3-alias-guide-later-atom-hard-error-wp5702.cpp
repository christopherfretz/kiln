// WP-5702 pins the present answer, which rejects a valid program: the guide
// of `A` is formed with the argument for `O`, so the whole clause is substituted,
// although `Z` fails its first part and the rest is not to be checked
// ([temp.constr.op]/2, [expr.prim.req.general]/5). With `M<int>::And` in
// place of the alias the first overload is chosen
// (p1-guide-constructor-later-atom-hard-error-run.cpp).
//@ std: c++20
//@ expect: compile-fail
//@ skip(clang): clang drops the guide without an error and takes the fallback
//@ diag: 16:17 error "static assertion failed due to requirement 'sizeof(T1) == 0'"
//@ diag: 16:17 error "static assertion failed due to requirement 'sizeof(T2) == 0'"
//@ diag: 16:17 error "static assertion failed due to requirement 'sizeof(T3) == 0'"
//@ diag: 16:17 error "static assertion failed due to requirement 'sizeof(T4) == 0'"
struct Z { static constexpr bool v = false; };
template <class T> struct Hard {
  static_assert(sizeof(T) == 0);
  using type = int;
};
template <class X> concept CV = true;
template <class O> struct M {
  template <class T> struct And {
    template <class U> And(T, U) requires(U::v && sizeof(Hard<O>) > 0) {}
    template <class U> And(T, U, ...) {}
  };
  template <class T> struct Cid {
    template <class U> Cid(T, U) requires(U::v && CV<typename Hard<O>::type>) {}
    template <class U> Cid(T, U, ...) {}
  };
  template <class T> struct Req {
    template <class U> Req(T, U) requires requires { typename U::type; typename Hard<O>::type; } {}
    template <class U> Req(T, U, ...) {}
  };
  template <class T> struct Exp {
    template <class U> Exp(T, U) requires requires { typename U::type; Hard<O>(); } {}
    template <class U> Exp(T, U, ...) {}
  };
  template <class T> using A1 = And<T>;
  template <class T> using A2 = Cid<T>;
  template <class T> using A3 = Req<T>;
  template <class T> using A4 = Exp<T>;
};
template <class O> auto f1(int) -> decltype(typename M<O>::A1(1, Z{}), 1) { return 1; }
template <class O> int f1(long) { return 2; }
template <class O> auto f2(int) -> decltype(typename M<O>::A2(1, Z{}), 1) { return 1; }
template <class O> int f2(long) { return 2; }
template <class O> auto f3(int) -> decltype(typename M<O>::A3(1, Z{}), 1) { return 1; }
template <class O> int f3(long) { return 2; }
template <class O> auto f4(int) -> decltype(typename M<O>::A4(1, Z{}), 1) { return 1; }
template <class O> int f4(long) { return 2; }
struct T1 {}; struct T2 {}; struct T3 {}; struct T4 {};
int i1 = f1<T1>(0);
int i2 = f2<T2>(0);
int i3 = f3<T3>(0);
int i4 = f4<T4>(0);
