// [temp.names]/5: diagnosing a non-template name after `.template` /
// `->template` before member lookup reports clang's single non-template error
// and note (with no cascading access, deprecation, deleted-function, or
// overload diagnostics) across private, deprecated, deleted, overloaded,
// `this->`, non-dependent-base, and erroneous-object cases (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 45:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 44:15 note "declared as a non-template here"
//@ diag: 50:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 49:31 note "declared as a non-template here"
//@ diag: 55:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 54:16 note "declared as a non-template here"
//@ diag: 60:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 59:16 note "declared as a non-template here"
//@ diag: 69:39 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 65:7 note "declared as a non-template here"
//@ diag: 67:35 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 65:7 note "declared as a non-template here"
//@ diag: 68:35 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 66:15 note "declared as a non-template here"
//@ diag: 87:18 error "excess elements in struct initializer"
//@ diag: 87:35 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 86:16 note "declared as a non-template here"
//@ diag: 88:18 error "excess elements in struct initializer"
//@ diag: 88:35 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 86:31 note "declared as a non-template here"
//@ diag: 94:18 error "no matching constructor for initialization of 'S9'"
//@ diag: 93:25 note "candidate constructor not viable: requires 1 argument, but 3 were provided"
//@ diag: 93:8 note "candidate constructor (the implicit copy constructor) not viable: requires 1 argument, but 3 were provided"
//@ diag: 93:8 note "candidate constructor (the implicit move constructor) not viable: requires 1 argument, but 3 were provided"
//@ diag: 98:23 error "reference to non-static member function must be called; did you mean to call it with no arguments?"
//@ diag: 98:35 error "'m2' following the 'template' keyword does not refer to a template"
//@ diag: 96:5 note "declared as a non-template here"
//@ diag: 76:60 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 82:33 note "in instantiation of template class 'bound_base::D<bound_base::E>' requested here"
//@ diag: 74:17 note "declared as a non-template here"
//@ diag: 78:60 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 74:45 note "declared as a non-template here"

namespace priv_mem {
class S { int m; };
int r(S* s) { return s->template m<int>(1); }
}

namespace depr_mem {
struct S { [[deprecated]] int m; };
int r(S* s) { return s->template m<int>(1); }
}

namespace del_fn {
struct S { int m(int) = delete; };
int r(S* s) { return s->template m<int>(1); }
}

namespace ovl_fn {
struct S { int m(int); int m(long); };
int r(S* s) { return s->template m<int>(1); }
}

namespace this_obj {
struct S {
  int m;
  typedef int td;
  int g() { return this->template m<int>(1); }
  int h() { return this->template td<int>(1); }
  auto k() -> decltype(this->template m<int>(1));
};
}

namespace bound_base {
struct B0 { int m; int fn(int); typedef int td; };
template<class T> struct D : B0, T {
  template<class V> auto g(V v) -> decltype(this->template m<V>(v)) { return 0; }
  template<class V> long g(...) { return 0; }
  template<class V> auto h(V v) -> decltype(this->template td<V>(v)) { return 0; }
  template<class V> long h(...) { return 0; }
};
struct E {};
int use(D<E>* w) { return (int)w->template g<int>(1) + (int)w->template h<int>(1); }
}

namespace err_base {
struct S { int m; typedef int td; };
int f() { return S(1, 2).template m<int>(1); }
int g() { return S(1, 2).template td<int>(1); }
}

namespace err_qual_and_bound_recovery {
struct B1 { template<class T> int f(T); };
struct S9 : B1 { int f; S9(int); };
int a() { return S9(1, 2, 3).B1::template f<int>(1); }

int m2(int);
struct S { int m; S gs(); };
int g(S s) { return s.gs.template m2<int>(1); }
}
