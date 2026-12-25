// [temp.dep.type]/1.2, /5: in a member class of a class template, and in a local
// class with a dependent base, an object of the class itself is of the current
// instantiation. The first name of `m.NS::Q::m()`, found at the definition,
// stands, so a `Q` that `NS` has not is an error at the definition, as clang 19
// and 22 and g++ 13, 14 and 16.1 say (WP-5792).
//@ expect: compile-fail
//@ diag: 15 error "no member named 'Q' in namespace 'NS'"
//@ diag: 16 error "no member named 'Q' in namespace 'NS'"
//@ diag: 20 error "no member named 'Q' in namespace 'NS'"
//@ diag: 21 error "no member named 'Q' in namespace 'NS'"
struct Base { int m(); };
namespace NS { using B = Base; }
template <class T> struct A {
  struct M {
    int a(M &m) { return m.NS::Q::m(); }
    int b() { return this->NS::Q::m(); }
  };
  int f() {
    struct L : T {
      int c(L &l) { return l.NS::Q::m(); }
      int d() { return this->NS::Q::m(); }
    };
    return 0;
  }
};
