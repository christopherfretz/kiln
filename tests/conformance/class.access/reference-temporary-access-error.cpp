// [class.access]/5: "field of type" is said of the constructor call that makes
// a member itself. The temporary that a reference member binds is no member,
// also after a member of class type in the same list. The access error leaves
// the reference bound, so the call on it is checked too (unlike for a
// temporary of an abstract class: abstract-reference-object-one-error.cpp).
//@ std: c++20
//@ expect: compile-fail
//@ strict-diags
//@ diag: 18:11 error "calling a private constructor of class 'P'"
//@ diag: 15:11 note "implicitly declared private here"
//@ diag: 19:24 error "calling a private constructor of class 'P'"
//@ diag: 15:11 note "implicitly declared private here"
//@ diag: 19:12 error "'this' argument to member function 'g' has type 'const P', but function is not marked const"
//@ diag: 15:43 note "'g' declared here"
class P { P(int); public: P(char *); void g(); };
struct Ok { Ok(); Ok(const Ok &); };
struct A { Ok w; const P &r; };
A a{Ok(), 1};
void t() { ((const P &)1).g(); }
