// [basic.lookup.qual.general]/2: `A` of `this->A::m()` names a class template where the
// expression is or in the class itself, and the class has a dependent base: clang 19 and
// 22 and g++ 13, 14 and 16.1 reject it at the definition, and so does kiln (WP-5817).
//@ expect: compile-fail
//@ diag: 29 error "use of class template 'A' requires template arguments"
//@ diag: 30 error "use of class template 'A' requires template arguments"
//@ diag: 33 error "use of class template 'A' requires template arguments"
//@ diag: 37 error "use of class template 'A' requires template arguments"
//@ diag: 47 error "use of class template 'A' requires template arguments"
//@ diag: 48 error "use of class template 'A' requires template arguments"
//@ diag: 49 error "use of class template 'A' requires template arguments"
//@ diag: 50 error "use of class template 'A' requires template arguments"
//@ diag: 51 error "use of class template 'A' requires template arguments"
//@ diag: 53 error "use of class template 'A' requires template arguments"
//@ diag: 54 error "use of class template 'A' requires template arguments"
//@ diag: 55 error "use of class template 'A' requires template arguments"
//@ diag: 58 error "use of class template 'A' requires template arguments"
//@ diag: 62 error "use of class template 'A' requires template arguments"
//@ diag: 64 error "use of class template 'A' requires template arguments"
//@ diag: 65 error "use of class template 'A' requires template arguments"
//@ diag: 66 error "use of class template 'A' requires template arguments"
//@ diag: 70 error "use of class template 'A' requires template arguments"
//@ diag: 72 error "use of class template 'A' requires template arguments"
//@ diag: 76 error "use of alias template 'A' requires template arguments"
//@ diag: 80 error "use of template template parameter 'A' requires template arguments"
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
