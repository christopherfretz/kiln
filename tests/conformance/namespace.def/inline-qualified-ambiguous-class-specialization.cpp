// WP-4543: [temp.spec.partial], [temp.expl.spec] and [basic.scope.scope]/7.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 21:29 error "reference to 'S' is ambiguous"
//@ diag: 15:28 note "candidate found by name lookup is 'C::S'"
//@ diag: 18:49 note "candidate found by name lookup is 'C::I::S'"
//@ diag: 27:3 error "unknown type name 'UnknownType'"
//@ diag: 30:22 error "reference to 'S' is ambiguous"
//@ diag: 15:28 note "candidate found by name lookup is 'C::S'"
//@ diag: 18:49 note "candidate found by name lookup is 'C::I::S'"
//@ diag: 35:3 error "unknown type name 'UnknownType'"

namespace C {
  template<class T> struct S;
  template<class T> using Outer = S<T>;
  using MemberType = int;
  inline namespace I { template<class T> struct S; }
}

template<class T> struct C::S<T*> {
  T* dependent;
  MemberType member;
  S();
  ~S();
  S* self;
  UnknownType partial;
};

template<> struct C::S<int> {
  MemberType member;
  S();
  ~S();
  S* self;
  UnknownType explicit_specialization;
};

#ifdef __KILN__
// Check that the recovery records leave both primary templates unchanged.
template<class T> concept Complete = requires { sizeof(T); };
static_assert(!Complete<C::Outer<int*>> && !Complete<C::I::S<int*>>);
static_assert(!Complete<C::Outer<int>> && !Complete<C::I::S<int>>);
#endif
