// A template named through a using-declaration: unqualified `id<...>` after
// `using ::lib::id;` and qualified `::other::id<...>` where `other` holds the
// using-declaration commit the same failed Deduction keys (spec/ast.md
// §18.14.12, [namespace.udecl]/1, WP-4979).
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: qualified-dependent-id-using.refs

namespace lib {
template <class T> struct id { using type = T; };
} // namespace lib
namespace other {
using ::lib::id;
} // namespace other

namespace user {
using ::lib::id;
template <class C> int u(C &&, typename id<typename C::iterator>::type * = nullptr) { return 1; }
int u(...) { return 2; }
int use_u() { return u(1); }

template <class C> int q(C &&, typename ::other::id<typename C::iterator>::type * = nullptr) { return 1; }
int q(...) { return 2; }
int use_q() { return q(1); }
} // namespace user
