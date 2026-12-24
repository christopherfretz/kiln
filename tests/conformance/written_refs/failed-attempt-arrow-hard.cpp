// A function named without a call before a `->` in the body of a template, a
// hard error. When the class has no such member, the `->` has its row,
// `(unresolved)` (a). When it has (e), the `->` has no row and no miss, a known
// gap (WP-5897, spec/ast.md §18.14.12): the right row is that of (a).
//@ std: c++20
//@ expect: compile-fail
//@ written-refs: failed-attempt-arrow-hard.refs
//@ diag: 18:37 error "base of member reference is a function; perhaps you meant to call it with no arguments?"
//@ diag: 21:9 note "in instantiation of function template specialization 'a<F>' requested here"
//@ diag: 18:44 error "no member named 'nope' in 'S'"
//@ diag: 19:37 error "base of member reference is a function; perhaps you meant to call it with no arguments?"
//@ diag: 21:18 note "in instantiation of function template specialization 'e<F>' requested here"

struct S { int size; };
struct F { static S *sf(); };

// WP-5897
template <class T> int a() { return T::sf->nope; }
template <class T> int e() { return T::sf->size; }

int x = a<F>() + e<F>();
