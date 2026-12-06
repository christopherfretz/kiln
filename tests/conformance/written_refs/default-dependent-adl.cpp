// The better ADL candidate is visible to only the second default substitution.
// With -DPROOF=1 both function templates have the same signature.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: default-dependent-adl.refs

namespace n {
struct List {};
int f(...);
short g(List);
}
template<class, class> struct Pair {};
template<class T, class L, class D = Pair<decltype(f(L{})), decltype(g(L{}))>>
struct Sel {};
template<class T> void choose(Sel<T, n::List>) {}
#ifndef PROOF
namespace n {
char f(List);
}
#endif
template<class T> void choose(Sel<T, n::List>) {}
