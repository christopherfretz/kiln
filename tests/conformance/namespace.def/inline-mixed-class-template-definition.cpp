// WP-4569: [class.pre]/3 and [basic.scope.scope]/7.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): accepts a qualified primary definition despite a competing class
//@ diag: 18:29 error "reference to 'S' is ambiguous"
//@ diag: 14:28 note "candidate found by name lookup is 'P::S'"
//@ diag: 16:31 note "candidate found by name lookup is 'P::I::S'"
//@ diag: 25:29 error "reference to 'S' is ambiguous"
//@ diag: 21:10 note "candidate found by name lookup is 'Q::S'"
//@ diag: 23:49 note "candidate found by name lookup is 'Q::I::S'"

namespace P {
  template<class T> struct S;
  template<class T> using Original = S<T>;
  inline namespace I { struct S; }
}
template<class T> struct P::S { int member; };

namespace Q {
  struct S;
  using Original = S;
  inline namespace I { template<class T> struct S; }
}
template<class T> struct Q::S { int member; };

template<class T> concept Complete = requires { sizeof(T); };
static_assert(!Complete<P::Original<int>> && !Complete<P::I::S>);
static_assert(!Complete<Q::Original> && !Complete<Q::I::S<int>>);
