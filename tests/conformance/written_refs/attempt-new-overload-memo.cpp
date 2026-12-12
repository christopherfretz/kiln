// A cached `Post` rejection replayed after a new overload that the call
// discards by arity (WP-4997, spec/ast.md §18.14.12). `h<int>` deduces,
// forms its specialization, and is rejected after deduction: the argument is
// a `const` rvalue, which `Wrap<U> &&` cannot bind. Its default template
// argument is a requires-expression, so the failed call `g(U{})` leaves its
// row in the deduction's key without failing the substitution. The second
// call reuses the cached specialization, which is the memoized replay: its
// rows are checked against the committed key's.
// - m1: the new `g(X, int, int)` requires three arguments, and the call has
//   one. The repeat's route set adds only that candidate, so the key is not
//   diverged.
// - m2: the new `g(int)` takes one argument and fails only in conversion,
//   so the key is diverged.
// attempt-new-overload-shadow.cpp covers the verifier's shadow repeat.
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-new-overload-memo.refs

namespace m1 {
struct X {};
int g(X, X);
template <class T> struct Wrap {};
template <class W, class U, bool V = requires { g(U{}); }> int h(W, Wrap<U> &&);
template <class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<X> &a) { return h<int>(0, static_cast<const Wrap<X> &&>(a)); }
int g(X, int, int);
int use2(const Wrap<X> &b) { return h<int>(0, static_cast<const Wrap<X> &&>(b)); }
} // namespace m1

namespace m2 {
struct X {};
int g(X, X);
template <class T> struct Wrap {};
template <class W, class U, bool V = requires { g(U{}); }> int h(W, Wrap<U> &&);
template <class W, class U> int h(W, const Wrap<U> &);
int use1(const Wrap<X> &a) { return h<int>(0, static_cast<const Wrap<X> &&>(a)); }
int g(int);
int use2(const Wrap<X> &b) { return h<int>(0, static_cast<const Wrap<X> &&>(b)); }
} // namespace m2
