// Concrete Alias substitution keys under point-of-use ADL at clang compat >= 22
// (WP-4665, spec/ast.md §18.14.1, §18.14.3): `Al<L1>` misses the sugared
// `alias_cache` and re-substitutes with canonical `<n::List>` after a better
// `n::f(List)` overload is declared, marking `alias:Al<n::List>` `diverged`
// and emitting the uncovered ordinary specialization row for `n::f`.
//@ std: c++20
//@ requires: clang>=22
//@ args: -fkiln-written-ref-keys
//@ written-refs: concrete-adl-divergence-alias.refs

namespace n {
struct List {};
int f(...);
}
template<class L> using Al = decltype(f(L{}));

using L1 = n::List;
using A1 = Al<n::List>;

namespace n {
char f(List);
}

using A2 = Al<L1>;
