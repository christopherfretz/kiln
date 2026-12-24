// A function named without a call before a `->` in the body of a template, a
// hard error. When the class has no such member, the `->` has its row,
// `(unresolved)` (a). When it has (e), the `->` has no row and no miss, a known
// gap (WP-5897, spec/ast.md §18.14.12): the right row is that of (a). A member
// function named without a call is the same in a body (b), an alias (C) and a
// default argument (D): no `(builtin)` row, which would be that of the call
// the error recovery makes (WP-6033).
//@ std: c++20
//@ expect: compile-fail
//@ written-refs: failed-attempt-arrow-hard.refs
//@ diag: 27:37 error "base of member reference is a function; perhaps you meant to call it with no arguments?"
//@ diag: 33:9 note "in instantiation of function template specialization 'a<F>' requested here"
//@ diag: 27:44 error "no member named 'nope' in 'S'"
//@ diag: 28:37 error "base of member reference is a function; perhaps you meant to call it with no arguments?"
//@ diag: 33:18 note "in instantiation of function template specialization 'e<F>' requested here"
//@ diag: 29:42 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 34:9 note "in instantiation of function template specialization 'b<F>' requested here"
//@ diag: 30:43 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 35:1 note "in instantiation of template type alias 'C' requested here"
//@ diag: 31:43 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 36:1 note "in instantiation of default argument for 'D<F>' required here"

struct S { int size; };
struct F { static S *sf(); S *mf(); };

// WP-5897
template <class T> int a() { return T::sf->nope; }
template <class T> int e() { return T::sf->size; }
template <class T> int b(T t) { return t.mf->size; }
template <class T> using C = decltype(T().mf->size);
template <class T, class U = decltype(T().mf->size)> struct D {};

int x = a<F>() + e<F>();
int y = b(F());
C<F> z;
D<F> d;
