// Concrete Alias substitution keys under point-of-use ADL at clang compat < 22
// (WP-4665, spec/ast.md §18.14.1, §18.14.3): `Al<L1>` hits the canonical
// `alias_cache` at compat 19, so no second substitution runs, `alias:Al<n::List>`
// remains `unaccounted=0` (not diverged), and no second `n::f` row is formed.
//@ std: c++20
//@ requires: clang<22
//@ args: -fkiln-written-ref-keys
//@ written-refs: concrete-adl-divergence-alias-compat19.refs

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
