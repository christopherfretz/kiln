// [temp.dep.type]/1.1, /5, [basic.lookup.qual.general]/3: in a friend defined
// in a class template or partial specialization, the class is the current
// instantiation although the friend's scope is the namespace. The first name
// of `c->NS::Q::m()`, found at the definition, stands, so a `Q` that only the
// `NS` of the dependent base has is an error at the definition, as in a
// member. clang 19 and 22 and g++ 13, 14 and 16.1 reject every form (WP-5792).
//@ expect: compile-fail
//@ std: c++20
//@ diag: 28 error "no member named 'Q' in namespace 'NS'"
//@ diag: 29 error "no member named 'Q' in namespace 'NS'"
//@ diag: 30 error "no member named 'Q' in namespace 'NS'"
//@ diag: 32 error "no member named 'Q' in namespace 'NS'"
//@ diag: 34 error "no member named 'Q' in namespace 'NS'"
//@ diag: 40 error "no member named 'Q' in namespace 'NS'"
//@ diag: 41 error "no member named 'Q' in namespace 'NS'"
//@ diag: 44 error "no member named 'Q' in namespace 'NS'"
//@ diag: 45 error "no member named 'Q' in namespace 'NS'"
//@ diag: 51 error "no member named 'Q' in namespace 'NS'"
//@ diag: 52 error "no member named 'Q' in namespace 'NS'"
//@ diag: 55 error "no member named 'Q' in namespace 'NS'"
struct Base { int m() { return 1; } };
struct OB { int m() { return 2; } };
namespace NS { using B = Base; }
struct W : OB { struct NS { using Q = OB; }; };

// A primary template: `C`, `C<T>` and a reference.
template <class T> struct C : T {
  friend int f1(C *c) { return c->NS::Q::m(); }
  friend int f2(C<T> *c) { return c->NS::Q::m(); }
  friend int f3(C &c) { return c.NS::Q::m(); }
  // A friend template.
  template <class U> friend int f4(C *c, U) { return c->NS::Q::m(); }
  // A member.
  int f5(C *c) { return c->NS::Q::m(); }
};

// Partial specializations.
template <class... T> struct P;
template <class T> struct P<T *> : T {
  friend int g1(P *c) { return c->NS::Q::m(); }
  int g2(P *c) { return c->NS::Q::m(); }
};
template <class T, class... Ts> struct P<T, Ts...> : T {
  friend int g3(P *c) { return c->NS::Q::m(); }
  int g4(P *c) { return c->NS::Q::m(); }
};

// A member class template, and the class around a friend's class.
template <class T> struct O : T {
  template <class U> struct M : T {
    friend int h1(M *c) { return c->NS::Q::m(); }
    int h2(M *c) { return c->NS::Q::m(); }
  };
  struct K {
    friend int h3(K *, O *c) { return c->NS::Q::m(); }
  };
};
