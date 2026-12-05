// WP-4570. Explicit instantiation and extern template must resolve the
// qualified template name unambiguously.
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 19:20 error "reference to 'S' is ambiguous"
//@ diag: 14:26 note "candidate found by name lookup is 'N::S'"
//@ diag: 16:28 note "candidate found by name lookup is 'N::I::S'"
//@ diag: 20:27 error "reference to 'S' is ambiguous"
//@ diag: 14:26 note "candidate found by name lookup is 'N::S'"
//@ diag: 16:28 note "candidate found by name lookup is 'N::I::S'"

namespace N {
template<class T> struct S {};
inline namespace I {
  template<class T> struct S {};
}
}
template struct N::S<int>;
extern template struct N::S<long>;

// Naming the inline namespace directly is unambiguous.
template struct N::I::S<int>;
extern template struct N::I::S<long>;
namespace Single {
inline namespace I {
  template<class T> struct S {};
}
}
template struct Single::S<int>;
extern template struct Single::S<long>;
