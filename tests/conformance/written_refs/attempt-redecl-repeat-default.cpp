// A `DefaultArg` key repeated after a redeclaration of the function the
// default template argument's call binds (WP-4985, spec/ast.md §18.14.12):
// the repeat's `Skip` binding coverage and the coverage test for
// `SpecUnkeyedKind` marks compare the bound function modulo redeclaration
// identity. `S<n::K>`'s second use binds the definition of `tj` where the
// first bound its declaration, and the key is not diverged. `T2<m::K>` is
// the negative: both runs bind `g`, but the redeclaration between them adds
// a default argument, so the key is diverged.
//@ std: c++17
//@ args: -fkiln-written-ref-keys
//@ written-refs: attempt-redecl-repeat-default.refs

namespace n { struct K {}; template <class T> int tj(const T &); }
template <class T, class U = decltype(tj(*(const T *)nullptr))> struct S {};
S<n::K> *a1;
namespace n { template <class T> int tj(const T &) { return 0; } }
S<n::K> *a2;

namespace m { struct K {}; int g(const K &, int); }
template <class T, class U = decltype(g(*(const T *)nullptr, 1))> struct T2 {};
T2<m::K> *b1;
namespace m { int g(const K &, int = 0); }
T2<m::K> *b2;
