// [temp.names]/5: after `.` or `->`, `template` may precede only an
// unqualified member template name or a simple-template-id qualifier
// (`X<args>::`), never `::`, `decltype(...)`, or a non-template-id
// qualifier `N::`, and lexical-scope fallback on concrete objects matches
// clang 19 and 22 per declaration kind (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 57:58 error "expected unqualified-id"
//@ diag: 58:55 error "expected unqualified-id"
//@ diag: 59:40 error "expected unqualified-id"
//@ diag: 60:37 error "expected unqualified-id"
//@ diag: 61:58 error "expected unqualified-id"
//@ diag: 62:55 error "expected unqualified-id"
//@ diag: 63:43 error "expected unqualified-id"
//@ diag: 64:61 error "expected unqualified-id"
//@ diag: 65:48 error "expected unqualified-id"
//@ diag: 66:54 error "expected unqualified-id"
//@ diag: 67:56 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 67:59 error "expected ';' after return statement"
//@ diag: 68:43 error "'old' following the 'template' keyword does not refer to a template"
//@ diag: 51:11 note "declared as a non-template here"
//@ diag: 68:46 error "expected ';' after return statement"
//@ diag: 69:62 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 70:49 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 86:21 error "'NSClass' following the 'template' keyword does not refer to a template"
//@ diag: 72:8 note "declared as a non-template here"
//@ diag: 87:21 error "'NSEnum' following the 'template' keyword does not refer to a template"
//@ diag: 73:6 note "declared as a non-template here"
//@ diag: 88:21 error "'NSEnumVal' following the 'template' keyword does not refer to a template"
//@ diag: 73:15 note "declared as a non-template here"
//@ diag: 89:21 error "'NSTypedef' following the 'template' keyword does not refer to a template"
//@ diag: 74:13 note "declared as a non-template here"
//@ diag: 90:21 error "'ns_var' following the 'template' keyword does not refer to a template"
//@ diag: 75:5 note "declared as a non-template here"
//@ diag: 91:21 error "'ns_fn' following the 'template' keyword does not refer to a template"
//@ diag: 76:5 note "declared as a non-template here"
//@ diag: 92:21 error "'local_v' following the 'template' keyword does not refer to a template"
//@ diag: 84:7 note "declared as a non-template here"
//@ diag: 93:21 error "'ns_ft' following the 'template' keyword does not refer to a template"
//@ diag: 80:23 note "declared as a non-template here"
//@ diag: 94:21 error "no member named 'NSCT' in 'S'"
//@ diag: 95:21 error "no member named 'NSAT' in 'S'"
//@ diag: 96:21 error "no member named 'ns_vt' in 'S'"
//@ diag: 97:21 error "no member named 'NSConcept' in 'S'"
//@ diag: 98:21 error "no member named 'TTP' in 'S'"
//@ diag: 67:56 error "no member named 'old' in 'S'"
//@ diag: 102:10 note "in instantiation of function template specialization 'c_dep<S>' requested here"

namespace old {
template<class> struct X { static int k() { return 1; } };
}
struct S : old::X<int> {
  template<class T = int> int f() { return 1; }
};
template<class T> int a_arrow(T* p) { return p->template ::old::X<int>::k(); }
template<class T> int b_dot(T& p) { return p.template ::old::X<int>::k(); }
int e_arrow(S* s) { return s->template ::old::X<int>::k(); }
int e_dot(S& s) { return s.template ::old::X<int>::k(); }
template<class T> int d_arrow(T* p) { return p->template decltype(*p)::k(); }
template<class T> int d_dot(T& r) { return r.template decltype(r)::k(); }
int d_concrete(S* s) { return s->template decltype(*s)::k(); }
template<class T> int q_dep(T* p) { return p->old::template ::X<int>::k(); }
int q_concrete(S* s) { return s->old::template ::X<int>::k(); }
template<class T> int j_scope() { return T::template ::old::X<int>::k(); }
template<class T> int c_dep(T* p) { return p->template old::X<int>::k(); }
int f_concrete(S* s) { return s->template old::X<int>::k(); }
template<class T> int no_args_dep(T* p) { return p->template f(); }
int no_args_concrete(S* s) { return s->template f(); }

struct NSClass {};
enum NSEnum { NSEnumVal };
typedef int NSTypedef;
int ns_var = 0;
int ns_fn() { return 0; }
template<class T> struct NSCT {};
template<class T> using NSAT = T;
template<class T> int ns_vt = 0;
template<class T> int ns_ft(T) { return 0; }
template<class T> concept NSConcept = true;
template<template<class> class TTP>
void lexical_fallback(S* s) {
  int local_v = 0;
  (void)local_v;
  (void)s->template NSClass<int>;
  (void)s->template NSEnum<int>;
  (void)s->template NSEnumVal<int>;
  (void)s->template NSTypedef<int>;
  (void)s->template ns_var<int>;
  (void)s->template ns_fn<int>;
  (void)s->template local_v<int>;
  (void)s->template ns_ft<int>(1);
  (void)s->template NSCT<int>;
  (void)s->template NSAT<int>;
  (void)s->template ns_vt<int>;
  (void)s->template NSConcept<int>;
  (void)s->template TTP<int>;
}

int use(S* s) {
  return c_dep(s);
}
