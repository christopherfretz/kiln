// [temp.dep.type]/5.4, [temp.res.general]/6: the object's class is the current
// instantiation and has no dependent base, so no instantiation can find an `A` in it:
// an error at the definition, although nothing is instantiated. clang 19 and 22 and
// g++ 13, 14 and 16.1 reject the same lines; kiln accepted those of a member class and
// of a local class (WP-5817).
//@ expect: compile-fail
//@ diag: 19 error "use of undeclared identifier 'A'"
//@ diag: 21 error "use of undeclared identifier 'A'"
//@ diag: 23 error "use of undeclared identifier 'A'"
//@ diag: 24 error "use of undeclared identifier 'A'"
//@ diag: 25 error "use of undeclared identifier 'A'"
//@ diag: 28 error "use of undeclared identifier 'A'"
//@ diag: 31 error "use of undeclared identifier 'A'"
//@ diag: 32 error "use of undeclared identifier 'A'"
//@ diag: 35 error "use of undeclared identifier 'A'"
//@ diag: 37 error "use of undeclared identifier 'A'"
//@ diag: 40 error "use of undeclared identifier 'A'"
//@ diag: 42 error "use of undeclared identifier 'A'"
template <class T> struct Primary { int f() { return this->A::m(); } };
template <class T> struct Partial;
template <class T> struct Partial<T *> { int f(Partial *p) { return p->A::m(); } };
template <class T> struct Outer {
  template <class U> struct Member { int f() { return this->A::m(); } };
  struct Plain { int f() { return this->A::m(); } };
  struct H { int f(Outer *p) { return p->A::m(); } };
  struct Later { int f(); };
  int local() {
    struct L { int f() { return this->A::m(); } } l;
    return l.f();
  }
  friend int fr(Outer *c) { return c->A::m(); }
  auto signature() -> decltype(this->A::m());
};
// Defined out of its class.
template <class T> int Outer<T>::Later::f() { return this->A::m(); }
struct Base { int m(); };
template <class T> struct Known : Base { int f() { return this->A::m(); } };
// Only the enclosing class has a dependent base.
template <class T> struct Enclosing : T {
  struct M { int f() { return this->A::m(); } };
  int g() {
    struct L { int f() { return this->A::m(); } } l;
    return l.f();
  }
};
