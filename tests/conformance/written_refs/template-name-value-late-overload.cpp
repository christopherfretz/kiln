// The late-overload twins of template-name-value-order.cpp ([temp.dep.candidate],
// [over.over], [temp.deduct.call]/6, WP-5109): an overload declared after the
// template definition joins neither the single function nor the overload
// set the definition found, so each specialization still fails (conflicting
// deduction; no overload matching the dependent target), with written
// references recorded as without.
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ written-refs: template-name-value-late-overload.refs
//@ diag: 26:38 error "no matching function for call to 'Apply'"
//@ diag: 32:16 note "in instantiation of function template specialization 'tmpl<E>' requested here"
//@ diag: 21:25 note "candidate template ignored: deduced conflicting types for parameter 'C' ('E' vs. 'A')"
//@ diag: 29:39 error "no matching function for call to 'Apply'"
//@ diag: 32:25 note "in instantiation of function template specialization 'tmpl2<E>' requested here"
//@ diag: 21:25 note "candidate function [with C = E] not viable: no overload of 'h' matching 'void (*)(E *)' for 2nd argument"
//@ diag: 29:69 error "address of overloaded function 'h' does not match required type 'void (E *)'"
//@ diag: 28:6 note "candidate function has type mismatch at 1st parameter (expected 'E *' but has 'D *')"
//@ diag: 27:6 note "candidate function has type mismatch at 1st parameter (expected 'E *' but has 'A *')"

template <class C> void Apply(C *c, void (*f)(C *)) { f(c); }
struct A {};
struct D {};
struct E {};
void g(A *);
template <class T> void tmpl(T *t) { Apply(t, g); }
void h(A *);
void h(D *);
template <class T> void tmpl2(T *t) { Apply(t, h); void (*p)(T *) = h; }
void g(E *);
void h(E *);
void i(E *e) { tmpl(e); tmpl2(e); }
