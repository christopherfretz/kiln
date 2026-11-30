// [temp.param]/5, [temp.param]/6: adjusting top-level cv-qualifiers on a
// non-type template parameter pack (`Same<Ts> auto... vs` and
// `const Same<Ts> auto... vs`) must attach the placeholder type-constraint
// before wrapping the type in a pack expansion.
//@ expect: compile-fail
//@ requires: clang>=22
//@ std: c++20
//@ diag: 15:15 error "constraints not satisfied for class template 'I'"
//@ diag: 17:16 error "constraints not satisfied for class template 'I'"

template <class T, class U> concept Same = __is_same(T, U);
template <class... Ts> struct O { template <Same<Ts> auto... vs> struct I {}; };
template <class... Ts> struct OC { template <const Same<Ts> auto... vs> struct I {}; };
O<int, long>::I<1, 2L> ok;
O<int, long>::I<1, 2> bad;
OC<int, long>::I<1, 2L> okc;
OC<int, long>::I<1, 2> badc;
