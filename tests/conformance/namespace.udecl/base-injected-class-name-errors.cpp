// [class.member.lookup]/6, [class.access.base], [namespace.udecl]/10,
// [namespace.udecl]/19: a using-declarator naming a base's
// injected-class-name is checked as any member using-declarator: two base
// specializations of one template make `TO` ambiguous, a private base's
// injected-class-name is inaccessible, and the declarator cannot be
// repeated.
//@ expect: compile-fail
//@ strict-diags
//@ diag: 20:12 error "member 'TO' found in multiple base classes of different types"
//@ diag: 17:42 note "member type 'TO<X, int>' found by ambiguous name lookup"
//@ diag: 17:42 note "member type 'TO<X, long>' found by ambiguous name lookup"
//@ diag: 26:12 error "'B' is a private member of 'B'"
//@ diag: 24:12 note "constrained by private inheritance here"
//@ diag: 23:8 note "member is declared here"
//@ diag: 32:12 error "redeclaration of using declaration"
//@ diag: 31:12 note "previous using declaration"
template <class Derived, class T> struct TO {};
struct X : TO<X, int>, TO<X, long> {};
struct Y : X {
  using X::TO;
};

struct B {};
struct P : private B {};
struct Q : P {
  using P::B;
};

struct M : B {};
struct R : M {
  using M::B;
  using M::B;
};
