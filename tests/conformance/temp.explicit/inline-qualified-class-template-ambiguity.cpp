// WP-4615: a qualified class template must be unambiguous for either instantiation form.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 16:20 error "reference to 'C' is ambiguous"
//@ diag: 13:26 note "candidate found by name lookup is 'N::C'"
//@ diag: 14:47 note "candidate found by name lookup is 'N::I::C'"
//@ diag: 17:27 error "reference to 'C' is ambiguous"
//@ diag: 13:26 note "candidate found by name lookup is 'N::C'"
//@ diag: 14:47 note "candidate found by name lookup is 'N::I::C'"

namespace N {
template<class T> struct C {};
inline namespace I { template<class T> struct C {}; }
}
template struct N::C<int>;
extern template struct N::C<long>;

template struct N::I::C<int>;
extern template struct N::I::C<long>;

namespace Single {
inline namespace I { template<class T> struct C {}; }
}
template struct Single::C<int>;
extern template struct Single::C<long>;
