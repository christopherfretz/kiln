// A passed `Deduce` step contradicts a failed key only when the regions it
// substituted contain the failing point's (WP-5001, spec/ast.md §18.14.12):
// a call substitutes the parameter types and a leading return type, an
// address taken for a target type the whole function type. `h<c::K>` fails
// at the trailing return type while `c::K` is incomplete and an address
// substitutes it for the second target, so the key is diverged.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-pass-mode.refs
void take(int (*)(long));
void take(int (*)(int), int);
namespace c { struct K; }
template <class T> auto h(int) -> typename T::type;
template <class T> int h(long) { return 0; }
void q1() { take(h<c::K>); }
namespace c { struct K { using type = int; }; }
void q2() { take(h<c::K>, 0); }
// `f` and `g` fail at the trailing return type in every address run; their
// calls pass the parameter types and fail at the signature, so neither
// `#deduce` key is diverged. Address, then call:
namespace a { struct K {}; }
template <class T> auto f(int) -> typename T::type;
template <class T> int f(long) { return 0; }
void p1() { take(f<a::K>); }
int x1 = f<a::K>(0);
// Call, then address:
template <class T> auto g(int) -> typename T::type;
template <class T> int g(long) { return 0; }
int x2 = g<a::K>(0);
void p2() { take(g<a::K>); }
