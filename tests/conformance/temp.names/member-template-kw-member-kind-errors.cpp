// [temp.names]/5: diagnosing a non-template name after `.template` /
// `->template` before member lookup reports clang's single non-template error
// and note (with no cascading access, deprecation, deleted-function, or
// overload diagnostics) across private, deprecated, deleted, overloaded,
// `this->`, non-dependent-base, and erroneous-object cases (WP-5530).
//@ expect: compile-fail
//@ std: c++20
//@ args: -ferror-limit=0
//@ strict-diags
//@ diag: 38:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 37:15 note "declared as a non-template here"
//@ diag: 43:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 42:31 note "declared as a non-template here"
//@ diag: 48:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 47:16 note "declared as a non-template here"
//@ diag: 53:34 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 52:16 note "declared as a non-template here"
//@ diag: 62:39 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 58:7 note "declared as a non-template here"
//@ diag: 60:35 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 58:7 note "declared as a non-template here"
//@ diag: 61:35 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 59:15 note "declared as a non-template here"
//@ diag: 80:18 error "excess elements in struct initializer"
//@ diag: 80:35 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 79:16 note "declared as a non-template here"
//@ diag: 81:18 error "excess elements in struct initializer"
//@ diag: 81:35 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 79:31 note "declared as a non-template here"
//@ diag: 69:60 error "'m' following the 'template' keyword does not refer to a template"
//@ diag: 75:33 note "in instantiation of template class 'bound_base::D<bound_base::E>' requested here"
//@ diag: 67:17 note "declared as a non-template here"
//@ diag: 71:60 error "'td' following the 'template' keyword does not refer to a template"
//@ diag: 67:45 note "declared as a non-template here"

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
