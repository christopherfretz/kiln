// A pseudo-destructor check that fails inside a requirement of a
// requires-expression still poisons its key scope: the Satisfaction key
// is charged (unaccounted=1), not complete (spec/ast.md §18.14.3,
// §18.14.12, [expr.prim.req.simple], WP-5029).
//@ std: c++20
//@ args: -fkiln-written-ref-keys
//@ written-refs: pseudo-dtor-requirement-attempt.refs

template <class T> T &&dv() noexcept;
struct X { ~X(); };
template <class T> concept K = requires { dv<T &>().~X(); };
static_assert(K<X>);
static_assert(!K<int>);
template <class T> concept KT = requires { dv<T &>().~T(); };
static_assert(KT<int>);
static_assert(!KT<int &>);
