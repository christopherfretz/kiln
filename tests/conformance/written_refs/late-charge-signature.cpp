// A late charge reaches a consumer through a function template
// specialization's bit (WP-5121, spec/ast.md §18.14.11). `g<ns::Tag>`'s
// declared return type makes a failed deduction of `probe`, conserved as
// certified into the specialization's signature extent. The call after
// `first_fn` is declared passes that step and marks the `Deduction` key
// `diverged`. `A<ns::Tag>` finds `g<ns::Tag>` in the memo and reads its bit,
// pending on the key: charged at the end of the unit, whether the alias is
// formed after the late charge (`ns`, reduced from real code) or before
// it (`o`). In the clean twin (`c`) nothing is declared between the two
// calls: the same consumer stays certified.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: late-charge-signature.refs

template <class T, T V> struct IC { static constexpr T value = V; };

namespace ns { struct Tag {}; }
template <class T> auto probe(T t) -> decltype(first_fn(t), 0);
long probe(...);
template <class T> auto g(T t) -> decltype(probe(t));
static_assert(sizeof(g(ns::Tag{})) == sizeof(long));
namespace ns { int first_fn(Tag); }
int after = probe(ns::Tag{});
template <class T> using A = IC<int, sizeof(decltype(g(T{})))>;
static_assert(A<ns::Tag>::value == sizeof(long));

namespace o { struct Tag {}; }
template <class T> auto probe_o(T t) -> decltype(first_o(t), 0);
long probe_o(...);
template <class T> auto g_o(T t) -> decltype(probe_o(t));
static_assert(sizeof(g_o(o::Tag{})) == sizeof(long));
template <class T> using A_o = IC<int, sizeof(decltype(g_o(T{})))>;
static_assert(A_o<o::Tag>::value == sizeof(long));
namespace o { int first_o(Tag); }
int after_o = probe_o(o::Tag{});

namespace c { struct Tag {}; }
template <class T> auto probe_c(T t) -> decltype(first_c(t), 0);
long probe_c(...);
template <class T> auto g_c(T t) -> decltype(probe_c(t));
static_assert(sizeof(g_c(c::Tag{})) == sizeof(long));
long after_c = probe_c(c::Tag{});
template <class T> using A_c = IC<int, sizeof(decltype(g_c(T{})))>;
static_assert(A_c<c::Tag>::value == sizeof(long));

// The same through a member function of a class template specialization
// (`m`, then its order twin `mo`, then its clean twin `mc`).
namespace m { struct Tag {}; }
template <class T> auto probe_m(T t) -> decltype(first_m(t), 0);
long probe_m(...);
template <class T> struct S_m { static auto f(T t) -> decltype(probe_m(t)); };
static_assert(sizeof(S_m<m::Tag>::f(m::Tag{})) == sizeof(long));
namespace m { int first_m(Tag); }
int after_m = probe_m(m::Tag{});
template <class T> using A_m = IC<int, sizeof(S_m<T>::f(T{}))>;
static_assert(A_m<m::Tag>::value == sizeof(long));

namespace mo { struct Tag {}; }
template <class T> auto probe_mo(T t) -> decltype(first_mo(t), 0);
long probe_mo(...);
template <class T> struct S_mo { static auto f(T t) -> decltype(probe_mo(t)); };
static_assert(sizeof(S_mo<mo::Tag>::f(mo::Tag{})) == sizeof(long));
template <class T> using A_mo = IC<int, sizeof(S_mo<T>::f(T{}))>;
static_assert(A_mo<mo::Tag>::value == sizeof(long));
namespace mo { int first_mo(Tag); }
int after_mo = probe_mo(mo::Tag{});

namespace mc { struct Tag {}; }
template <class T> auto probe_mc(T t) -> decltype(first_mc(t), 0);
long probe_mc(...);
template <class T> struct S_mc { static auto f(T t) -> decltype(probe_mc(t)); };
static_assert(sizeof(S_mc<mc::Tag>::f(mc::Tag{})) == sizeof(long));
long after_mc = probe_mc(mc::Tag{});
template <class T> using A_mc = IC<int, sizeof(S_mc<T>::f(T{}))>;
static_assert(A_mc<mc::Tag>::value == sizeof(long));
