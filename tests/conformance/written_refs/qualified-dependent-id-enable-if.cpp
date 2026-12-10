// A failure inside a qualified `::enable_if<...>::type` commits the same
// Failed Deduction key as `enable_if<...>::type` (spec/ast.md §18.14.12,
// [temp.deduct.general]/8, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-enable-if.refs

template <bool B, class T = void> struct enable_if {};
template <class T> struct enable_if<true, T> { using type = T; };
template <class T> struct is_int { static constexpr bool value = false; };
template <> struct is_int<int> { static constexpr bool value = true; };

namespace lib {
template <class C> int u(C, typename enable_if<is_int<typename C::iterator>::value>::type * = nullptr) { return 1; }
int u(...) { return 2; }
int use_u() { return u(1); }

template <class C> int q(C, typename ::enable_if<is_int<typename C::iterator>::value>::type * = nullptr) { return 1; }
int q(...) { return 2; }
int use_q() { return q(1); }
} // namespace lib
