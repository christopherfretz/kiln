// [temp.names]/5: after `.` or `->`, `template` may precede only an
// unqualified member template name or a simple-template-id qualifier
// (`X<args>::`), never `::`, `decltype(...)`, or a non-template-id
// qualifier `N::` (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ strict-diags
//@ diag: 34:58 error "expected unqualified-id"
//@ diag: 35:55 error "expected unqualified-id"
//@ diag: 36:40 error "expected unqualified-id"
//@ diag: 37:37 error "expected unqualified-id"
//@ diag: 38:58 error "expected unqualified-id"
//@ diag: 39:55 error "expected unqualified-id"
//@ diag: 40:43 error "expected unqualified-id"
//@ diag: 41:61 error "expected unqualified-id"
//@ diag: 42:48 error "expected unqualified-id"
//@ diag: 43:54 error "expected unqualified-id"
//@ diag: 44:56 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 44:59 error "expected ';' after return statement"
//@ diag: 45:43 error "'old' following the 'template' keyword does not refer to a template"
//@ diag: 28:11 note "declared as a non-template here"
//@ diag: 45:46 error "expected ';' after return statement"
//@ diag: 46:62 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 47:49 error "a template argument list is expected after a name prefixed by the template keyword"
//@ diag: 44:56 error "no member named 'old' in 'S'"
//@ diag: 50:10 note "in instantiation of function template specialization 'c_dep<S>' requested here"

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

int use(S* s) {
  return c_dep(s);
}
