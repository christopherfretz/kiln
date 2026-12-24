// [basic.lookup.qual.general]/2: `A` of `this->A::m()` names a class template where the
// expression is or in the class itself, and the class has a dependent base: clang 19 and
// 22 and g++ 13, 14 and 16.1 reject it at the definition, and so does kiln (WP-5817).
//@ expect: compile-fail
//@ diag: 44 error "use of class template 'A' requires template arguments"
//@ diag: 45 error "use of class template 'A' requires template arguments"
//@ diag: 48 error "use of class template 'A' requires template arguments"
//@ diag: 52 error "use of class template 'A' requires template arguments"
//@ diag: 62 error "use of class template 'A' requires template arguments"
//@ diag: 63 error "use of class template 'A' requires template arguments"
//@ diag: 64 error "use of class template 'A' requires template arguments"
//@ diag: 65 error "use of class template 'A' requires template arguments"
//@ diag: 66 error "use of class template 'A' requires template arguments"
//@ diag: 68 error "use of class template 'A' requires template arguments"
//@ diag: 69 error "use of class template 'A' requires template arguments"
//@ diag: 70 error "use of class template 'A' requires template arguments"
//@ diag: 73 error "use of class template 'A' requires template arguments"
//@ diag: 77 error "use of class template 'A' requires template arguments"
//@ diag: 79 error "use of class template 'A' requires template arguments"
//@ diag: 80 error "use of class template 'A' requires template arguments"
//@ diag: 81 error "use of class template 'A' requires template arguments"
//@ diag: 85 error "use of class template 'A' requires template arguments"
//@ diag: 87 error "use of class template 'A' requires template arguments"
//@ diag: 91 error "use of alias template 'A' requires template arguments"
//@ diag: 95 error "use of template template parameter 'A' requires template arguments"
//@ diag: 105 error "use of class template 'A' requires template arguments"
//@ diag: 106 error "use of class template 'A' requires template arguments"
//@ diag: 107 error "use of class template 'A' requires template arguments"
//@ diag: 108 error "use of class template 'A' requires template arguments"
//@ diag: 109 error "use of class template 'A' requires template arguments"
//@ diag: 110 error "use of class template 'A' requires template arguments"
//@ diag: 111 error "use of class template 'A' requires template arguments"
//@ diag: 112 error "use of class template 'A' requires template arguments"
//@ diag: 113 error "use of class template 'A' requires template arguments"
//@ diag: 114 error "use of class template 'A' requires template arguments"
//@ diag: 115 error "use of class template 'A' requires template arguments"
//@ diag: 116 error "use of class template 'A' requires template arguments"
//@ diag: 118 error "use of class template 'A' requires template arguments"
//@ diag: 120 error "use of class template 'A' requires template arguments"
//@ diag: 121 error "use of class template 'A' requires template arguments"
namespace class_template {
template <class U> struct A;
template <class T> struct C : T {
  int f() { return this->A::m(); }
  int g(C *p) { return p->A::m(); }
};
template <class T> struct P;
template <class T> struct P<T *> : T { int f() { return this->A::m(); } };
}  // namespace class_template
namespace own {
template <class T> struct C : T { template <class U> struct A {};
  int f() { return this->A::m(); } };
}  // namespace own
// `x->` with an `operator->` of the class itself: the type of `x` is known, whatever the
// operator returns, so the template found ends the search here too.
namespace own_arrow {
template <class U> struct A;
struct Other { int m(); };
template <class T> struct C : T {
  C *operator->();
  C &r;
  int object(C &c) { return c->A::m(); }
  int this_() { return (*this)->A::m(); }
  int member(C &c) { return c.r->A::m(); }
  template <class V> int member_template(C &c, V) { return c->A::m(); }
  int lambda(C &c) { return [&](auto) { return c->A::m(); }(0); }
  int later(C &c);
  friend int friend_(C &c) { return c->A::m(); }
  friend int friend_pointer(C *c) { return c->A::m(); }
  struct M { int nested(C &c) { return c->A::m(); } };
  // The access around it, in its argument and after it, on a `T`, is not an error.
  int argument(C &c, T &t) { return t.A::m(
      c->A::m(
          t.A::m())); }
  int after(T &t) { return t.A::m(); }
};
template <class T> int C<T>::later(C &c) { return c->A::m(); }
template <class T> struct P;
template <class T> struct P<T *> : T { P *operator->(); int f(P &c) { return c->A::m(); } };
template <class T> struct Class : T { Other *operator->(); int f(Class &c) { return c->A::m(); } };
template <class T> struct Dependent : T { T *operator->(); int f(Dependent &c) { return c->A::m(); } };
template <class T> struct Chain : T {
  struct R { T *operator->(); };
  R operator->();
  int f(Chain &c) { return c->A::m(); }
};
template <class T> struct NoBase { T *operator->(); int f(NoBase &c) { return c->A::m(); } };
}  // namespace own_arrow
namespace own_arrow_alias {
template <class U> using A = U;
template <class T> struct C : T { C *operator->(); int f(C &c) { return c->A::m(); } };
}  // namespace own_arrow_alias
template <class T, template <class> class A> struct Parameter : T {
  Parameter *operator->();
  int f(Parameter &c) { return c->A::m(); }
};
// The type of `x` is written in the class, or that of an object with such a type.
namespace own_arrow_objects {
template <class U> struct A;
template <class U> using Same = U;
template <class T> struct C : T {
  C *operator->();
  C &r;
  struct H { C &r; };
  int cast(H h) { return static_cast<C &>(h.r)->A::m(); }
  int c_cast(H h) { return ((C &)h.r)->A::m(); }
  int new_() { return (*new C)->A::m(); }
  int temporary() { return C()->A::m(); }
  int braces() { return C{}->A::m(); }
  int element(C *c) { return c[0]->A::m(); }
  int step(C *c) { return (*c++)->A::m(); }
  int statement(C &c) { return __extension__({ c; })->A::m(); }
  int member() { return this->r.r->A::m(); }
  int alias(Same<C> &c) { return c->A::m(); }
  int typedef_(C &c) { typedef C D; D &d = c; return d->A::m(); }
  int typeof_(__typeof__(C) &c) { return c->A::m(); }
  int i;
  int member_index(C *c) { return c[c->i + 1]->A::m(); }
  union { C *p; int j; };
  int anonymous() { return (*p)->A::m(); }
  int local_anonymous() { union { C *q; int k; }; return (*q)->A::m(); }
};
}  // namespace own_arrow_objects
