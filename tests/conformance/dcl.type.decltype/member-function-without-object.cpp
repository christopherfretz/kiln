// WP-4549: each decltype operand diagnoses its own objectless member functions.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 17:24 error "call to non-static member function without an object argument"
//@ diag: 18:29 error "call to non-static member function without an object argument"
//@ diag: 19:37 error "call to non-static member function without an object argument"
//@ diag: 20:49 error "call to non-static member function without an object argument"
//@ diag: 21:30 error "call to non-static member function without an object argument"
//@ diag: 22:36 error "call to non-static member function without an object argument"
//@ diag: 23:43 error "call to non-static member function without an object argument"
//@ diag: 24:31 error "call to non-static member function without an object argument"
//@ diag: 27:31 error "call to non-static member function without an object argument"
//@ diag: 29:39 error "call to non-static member function without an object argument"
//@ diag: 30:21 note "in instantiation of default argument for 'DT<P>' required here"
//@ diag: 32:32 error "call to non-static member function without an object argument"
struct P { void pf(); };
void comma(decltype(P::pf, 0));
void comparison(decltype(P::pf == 0));
void conditional(decltype(true ? P::pf : 0));
void nested_conditional(decltype(true ? 0 : (P::pf, 0)));
void size(decltype(sizeof(P::pf)));
void no_throw(decltype(noexcept(P::pf)));
void erased(decltype(static_cast<void>(P::pf))*);
void outer_scope(decltype((P::pf, sizeof(decltype(0)), 0)));

struct Scope { using type = int; };
using Qualified = decltype(P::pf, Scope{})::type;

template<class T, class = decltype(T::pf, 0)> struct DT { using type = int; };
using Substituted = DT<P>::type;

void still_checked(decltype(P::pf, 0));
