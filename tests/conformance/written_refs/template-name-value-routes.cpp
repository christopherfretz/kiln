// A function template (or overloaded function) named as a value in an
// argument, initializer, cast, return or non-type template argument carries
// complete lookup routes, including when the template has explicit
// specializations and when the use resolves only per specialization because
// its target type is dependent ([over.over]/1, [over.over]/3,
// [temp.deduct.funcaddr], [temp.deduct.call]/6, [temp.expl.spec],
// [basic.lookup.unqual], WP-4964, WP-5109). A non-dependent overload set
// resolved against a dependent target is formed again per specialization, so
// each specialization's row names what it selected with the pattern lookup's
// routes; a member template exposed to a dependent base stays fail-closed.
//@ std: c++20
//@ written-refs: template-name-value-routes.refs

namespace lib {
template <class C, typename F> void ForEach(const C &c, F f) { f(c); }
template <class C> void Apply(C *c, void (*f)(C *)) { f(c); }
template <typename T> static void Delete(T *x) { delete x; }
struct A {};
struct B {};
struct D {};
template <> void Delete<A>(A *) {}
template <> void Delete(B *) {}
void g(A *);
void g(B *);
void g(D *);
} // namespace lib

// The single-TU test-runner shape: a static function template's explicit
// arguments passed to a deduced functor parameter, unqualified from inside the
// namespace and qualified (through a using-declaration of the callee) from
// outside it.
namespace lib {
struct Repeater {
  A *a;
  ~Repeater();
};
Repeater::~Repeater() { ForEach(a, Delete<A>); }
} // namespace lib
namespace user {
using lib::ForEach;
struct Suite {
  lib::A *a;
  lib::B *b;
  lib::D *d;
  ~Suite();
};
Suite::~Suite() {
  ForEach(a, lib::Delete<lib::A>);
  ForEach(b, &lib::Delete<lib::B>);
  ForEach(d, lib::Delete<lib::D>);
  // No explicit arguments: deduced from the parameter or target type.
  lib::Apply(a, lib::Delete);
  lib::Apply(b, &lib::Delete);
  void (*p)(lib::A *) = lib::Delete;
  void (*q)(lib::B *) = &lib::Delete;
}
} // namespace user

// Inside templates: the explicit specialization or the implicit one, selected
// per specialization by a dependent call argument, initializer, cast, return
// type or non-type template parameter.
namespace lib {
template <class T> void tmpl(T *t, A *a) {
  ForEach(a, Delete<A>);
  ForEach(t, Delete<T>);
  Apply(a, Delete);
  Apply(t, Delete);
  Apply(t, &Delete);
  Apply(t, (Delete));
  Apply(t, g);
  void (*p)(T *) = Delete;
  void (*q)(T *) = &Delete;
  void (*r)(T *) = g;
  auto s = static_cast<void (*)(T *)>(Delete);
}
template <class T> void (*ret())(T *) { return Delete; }
template <class T> struct Holder {
  template <void (*)(T *)> struct X {};
  X<Delete> x;
  X<&Delete> y;
};
template <class T> auto trailing(T *t) -> decltype(Apply(t, Delete)) { Apply(t, Delete); }
template <class T> void generic(T *t) {
  auto l = [](auto *u) { Apply(u, Delete); };
  l(t);
}
void inst(A *a, B *b, D *d) {
  tmpl(a, a);
  tmpl(b, a);
  tmpl(d, a);
  ret<A>();
  ret<D>();
  Holder<B> hb;
  Holder<D> hd;
  trailing(a);
  generic(b);
}
} // namespace lib

namespace qual {
template <class T> void tmpl(T *t) {
  lib::Apply(t, lib::Delete);
  void (*p)(T *) = &lib::Delete;
}
void inst(lib::A *a, lib::D *d) {
  tmpl(a);
  tmpl(d);
}
} // namespace qual

// Member templates: final class (complete, empty routes) and a class template
// with a dependent base beside the base declaring the member (fail-closed).
struct Base {
  template <typename T> static void bsf(T *) {}
};
struct Empty {};
struct Fin : Base {
  template <class T> void run(T *p) { lib::Apply(p, bsf); }
};
template <class X> struct DepBase : Base, X {
  template <class T> void run(T *p) { lib::Apply(p, bsf); }
};
void members(lib::A *a) {
  Fin f;
  f.run(a);
  DepBase<Empty> d;
  d.run(a);
}
