// A late charge stays pending until the end of the unit (spec/ast.md
// §18.14.11, WP-5121; a known limit of WP-5107). `g<ns::Tag>`'s declared
// return type calls `probe`, whose template candidate fails because
// `first_fn` is not declared yet; the failed deduction is certified when
// `g<ns::Tag>` is formed and is conserved into its bit, which is published
// pending on it. Once `first_fn` is declared, `probe(ns::Tag{})` succeeds
// and marks the failed deduction diverged. `A<ns::Tag>`, formed after the
// divergence, finds `g<ns::Tag>` in the memo and waits on the key: it is
// charged at the end of the unit (`cert=0`; its value is `sizeof(long)`
// here and `sizeof(int)` in the twin that declares `first_fn` first, where
// it is certified). The Rust test `holder_charges_late_settles`
// (crates/kiln_parse/tests/written_refs.rs) runs both twins.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: holder-charges-late.refs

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
