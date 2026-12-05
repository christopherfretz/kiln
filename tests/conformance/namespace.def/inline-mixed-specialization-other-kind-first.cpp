// WP-4569: [temp.names], [temp.expl.spec] and [temp.spec.partial].
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ skip(clang): different recovery when lookup finds the other kind first
//@ diag: 28:19 error "reference to 'vt' is ambiguous"
//@ diag: 25:28 note "candidate found by name lookup is 'V::vt'"
//@ diag: 26:46 note "candidate found by name lookup is 'V::I::vt'"
//@ diag: 29:26 error "reference to 'vt' is ambiguous"
//@ diag: 25:28 note "candidate found by name lookup is 'V::vt'"
//@ diag: 26:46 note "candidate found by name lookup is 'V::I::vt'"
//@ diag: 35:22 error "reference to 'S' is ambiguous"
//@ diag: 32:25 note "candidate found by name lookup is 'C::S'"
//@ diag: 33:49 note "candidate found by name lookup is 'C::I::S'"
//@ diag: 35:31 error "unknown type name 'UnknownType'"
//@ diag: 36:29 error "reference to 'S' is ambiguous"
//@ diag: 32:25 note "candidate found by name lookup is 'C::S'"
//@ diag: 33:49 note "candidate found by name lookup is 'C::I::S'"
//@ diag: 36:37 error "unknown type name 'UnknownType'"
//@ diag: 37:29 error "reference to 'S' is ambiguous"
//@ diag: 32:25 note "candidate found by name lookup is 'C::S'"
//@ diag: 33:49 note "candidate found by name lookup is 'C::I::S'"

namespace V {
  template<class T> struct vt;
  inline namespace I { template<class T> int vt; }
}
template<> int V::vt<int> = 7;
template<class T> int V::vt<T*> = 7;

namespace C {
  template<class T> int S;
  inline namespace I { template<class T> struct S; }
}
template<> struct C::S<int> { UnknownType member; };
template<class T> struct C::S<T*> { UnknownType member; };
template<class T> struct C::S<T>* ptr;

template<class T> concept Complete = requires { sizeof(T); };
static_assert(!Complete<C::I::S<int>> && !Complete<C::I::S<int*>>);
