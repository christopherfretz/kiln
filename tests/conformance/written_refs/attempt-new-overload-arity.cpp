// A failed attempt repeated after a new overload is declared is the same
// attempt when its call discards the new overload by arity alone (WP-4997,
// spec/ast.md §18.14.12). The repeat's route set for the failed call has one
// more route, to a candidate that needs more arguments than the call has or,
// with no function parameter pack and no ellipsis, takes fewer. Overload
// resolution drops such a candidate before deduction or any conversion
// ([over.match.viable]/2, [temp.deduct.call]/1), every other field of the
// rows, the delegations, the failure point and the outcome compare equal,
// and no key below is diverged. Each key keeps its first run's routes.
// - a: a tooling client's shape. `Val c(k)` tries `Val(const T &)` with
//   `T = K` before it selects `Val(...)`, and the default template
//   argument's `toJSON(...)` has one argument. The new
//   `toJSON(const T &, int)` requires two.
// - b: the same for a non-template candidate that requires two.
// - c: a call with two arguments, and a new non-template candidate with one
//   parameter.
// - d: a call with two arguments, and a new function template candidate
//   with one parameter.
// - e: two new candidates, one too long and one too short, in one repeat.
// - f: a candidate made visible by a using-declaration in the associated
//   namespace that requires two arguments. The declarations a
//   using-declaration introduces are fixed at its point ([namespace.udecl]),
//   and every redeclaration of the target requires two.
// The negative tests are attempt-new-overload-diverge.cpp and
// attempt-redecl-repeat-diverge.cpp.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-new-overload-arity.refs

namespace a {
struct Val;
struct K {};
template <typename T> Val toJSON(const T *);
struct Val {
  Val(const Val &) {}
  Val(...) {}
  template <typename T, typename = decltype(toJSON(*(const T *)nullptr))> Val(const T &) {}
};
void use1(const K &k) { Val c(k); }
template <typename T> Val toJSON(const T &, int);
void use2(const K &k) { Val c(k); }
}

namespace bn {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool b(int) { return true; }
template <class T> constexpr bool b(...) { return false; }
bool b1 = b<bn::K>(0);
namespace bn { int g(const K &, int); }
bool b2 = b<bn::K>(0);

namespace cn {
struct K {};
struct W {};
int g(const W &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr, 0))> constexpr bool c(int) { return true; }
template <class T> constexpr bool c(...) { return false; }
bool c1 = c<cn::K>(0);
namespace cn { int g(const K &); }
bool c2 = c<cn::K>(0);

namespace dn {
struct K {};
struct W {};
int g(const W &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr, 0))> constexpr bool d(int) { return true; }
template <class T> constexpr bool d(...) { return false; }
bool d1 = d<dn::K>(0);
namespace dn { template <class U> int g(const U &); }
bool d2 = d<dn::K>(0);

namespace en {
struct K {};
struct W {};
int g(const W &, int);
}
template <class T, class = decltype(g(*(const T *)nullptr, 0))> constexpr bool e(int) { return true; }
template <class T> constexpr bool e(...) { return false; }
bool e1 = e<en::K>(0);
namespace en {
int g(const K &);
template <class U> int g(const U &, int, int);
}
bool e2 = e<en::K>(0);

namespace fm { template <class T> int g(const T &, int); }
namespace fn {
struct K {};
struct W {};
int g(const W &);
}
template <class T, class = decltype(g(*(const T *)nullptr))> constexpr bool f(int) { return true; }
template <class T> constexpr bool f(...) { return false; }
bool f1 = f<fn::K>(0);
namespace fn { using fm::g; }
bool f2 = f<fn::K>(0);
