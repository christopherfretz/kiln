// A failed function template deduction whose SFINAE failure sits inside the
// template arguments of a qualified dependent template-id commits the same
// Failed Deduction key as the unqualified spelling (spec/ast.md §18.14.12,
// [temp.deduct.general]/8, WP-4979): `lib::id<...>::type`,
// `::lib::id<...>::type` and `::other::id<...>::type` against `id<...>::type`.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-deduce.refs

namespace other {
template <class T> struct id { using type = T; };
} // namespace other

namespace lib {
template <class T> struct id { using type = T; };

template <class C> int u(C &&, typename id<typename C::iterator>::type * = nullptr) { return 1; }
int u(...) { return 2; }
int use_u() { return u(1); }

template <class C> int q(C &&, typename lib::id<typename C::iterator>::type * = nullptr) { return 1; }
int q(...) { return 2; }
int use_q() { return q(1); }

template <class C> int g(C &&, typename ::lib::id<typename C::iterator>::type * = nullptr) { return 1; }
int g(...) { return 2; }
int use_g() { return g(1); }

template <class C> int o(C &&, typename ::other::id<typename C::iterator>::type * = nullptr) { return 1; }
int o(...) { return 2; }
int use_o() { return o(1); }
} // namespace lib
