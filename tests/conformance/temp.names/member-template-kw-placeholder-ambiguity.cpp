// [temp.names]/5, [basic.scope.scope]/5 (P2169): an ambiguous set of
// placeholder `_` members after `.template` / `->template` falls through to
// member lookup and diagnoses placeholder ambiguity (parse time, template
// instantiation, and anonymous-union members) matching clang 19 and 22
// (WP-5530).
//@ expect: compile-fail
//@ std: c++26
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 22:34 error "ambiguous reference to placeholder '_', which is defined multiple times"
//@ diag: 21:16 note "placeholder declared here"
//@ diag: 21:23 note "placeholder declared here"
//@ diag: 26:35 error "ambiguous reference to placeholder '_', which is defined multiple times"
//@ diag: 25:24 note "placeholder declared here"
//@ diag: 25:34 note "placeholder declared here"
//@ diag: 23:53 error "ambiguous reference to placeholder '_', which is defined multiple times"
//@ diag: 24:22 note "in instantiation of function template specialization 'r2<S>' requested here"
//@ diag: 21:16 note "placeholder declared here"
//@ diag: 21:23 note "placeholder declared here"

struct S { int _; int _; };
int r(S* s) { return s->template _<int>(1); }
template<class T> int r2(T* s) { return s->template _<int>(1); }
int q(S* s) { return r2(s); }
struct U { union { int _; }; int _; };
int ru(U* u) { return u->template _<int>(1); }
