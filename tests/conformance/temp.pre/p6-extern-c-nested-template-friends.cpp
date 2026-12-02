// [temp.pre], [dcl.link]: an invalid class template suppresses nested linkage errors.
//@ std: c++26
//@ expect: compile-fail
//@ strict-diags
//@ diag: 14:3 error "templates must have C++ linkage"
//@ diag: 13:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 23:5 error "templates must have C++ linkage"
//@ diag: 13:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 24:5 error "templates must have C++ linkage"
//@ diag: 13:1 note "extern \"C\" language linkage specification begins here"
//@ diag: 26:3 error "templates must have C++ linkage"
//@ diag: 13:1 note "extern \"C\" language linkage specification begins here"
extern "C" {
  template<class U> struct A {
    template<class T> void m(T);
    template<class T> friend void f(T);
    template<class T> struct Nested {};
    struct Plain {
      template<class T> void n(T);
    };
  };
  struct B {
    template<class T> void n(T);
    template<class T> friend void g(T);
  };
  template<class T> void h(T);
}
