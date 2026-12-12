// Declaration-order twins of template-name-value-routes.cpp ([temp.point],
// [temp.dep.candidate], [temp.expl.spec]/7, [over.over], WP-5109): a non-dependent
// overload set resolved per specialization by a dependent target selects an
// explicit specialization declared after the template definition but before
// the instantiation (the row names it), and a member template named as a
// pointer-to-member non-type template argument for a dependent parameter
// records each specialization's row. A member template of a non-dependent
// base named through the class template itself (`&D::m`) is accessible in
// the instantiation ([class.protected]) whether or not written references
// are recorded.
//@ std: c++20
//@ written-refs: template-name-value-order.refs

namespace lib {
template <class C> void Apply(C *c, void (*f)(C *)) { f(c); }
template <typename T> void Delete(T *x) { delete x; }
struct A {};
struct E {};
template <class T> void tmpl(T *t) {
  Apply(t, Delete);
  void (*p)(T *) = Delete;
}
template <> void Delete<E>(E *) {}
void i(E *e, A *a) {
  tmpl(e);
  tmpl(a);
}
} // namespace lib

namespace ptm {
struct B {
  template <class T> void m(T *);
};
template <class T, void (B::*)(T *)> struct X {};
template <class T> void f() { X<T, &B::m> x; }
template void f<int>();
} // namespace ptm

namespace prot {
class B {
protected:
  template <class T> void m(T *) {}
};
template <class X> struct D : B {
  template <class T> void r() { void (D::*q)(T *) = &D::m; }
};
void i() { D<int>().r<int>(); }
} // namespace prot
