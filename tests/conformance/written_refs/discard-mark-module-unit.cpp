// Discarded-only marks in a module unit (spec/ast.md §18.14.13): the unit
// of discard-mark-module-image.cpp compiled on its own. `k(S{})` tries
// `k(const W<S, int *, int> &)`, whose conversion selects the partial
// specialization `W<T, int *, T::type>`, and discards it; the partial-match
// key is marked with that candidate.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: discard-mark-module-unit.refs
export module discard_mark_mod;
export namespace sm {
struct S { using type = int; };
template <class T, class U, class = void> struct W { static const int v = 0; };
template <class T> struct W<T, int *, typename T::type> { static const int v = 2; };
inline int k(const W<S, int *, int> &) { return 1; }
inline int k(...) { return 0; }
inline int in_unit() { return k(S{}); }
} // namespace sm
