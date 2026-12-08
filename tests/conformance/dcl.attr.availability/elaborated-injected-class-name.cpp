// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4848):
// under clang < 22, an elaborated-type-specifier naming an
// injected-class-name (own, enclosing, or inherited) emits no
// unavailable error, while qualified names still error. See
// elaborated-injected-class-name-clang22.cpp for clang >= 22.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang<22
//@ diag: 22:27 error "'US' is unavailable: s"
//@ diag: 19:42 note "'US' has been explicitly marked unavailable here"
//@ diag: 29:29 error "'UO' is unavailable: o"
//@ diag: 26:42 note "'UO' has been explicitly marked unavailable here"
//@ diag: 34:13 error "'UB' is unavailable: b"
//@ diag: 33:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 36:27 error "'UB' is unavailable: b"
//@ diag: 33:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 38:20 error "'UB' is unavailable: b"
//@ diag: 33:42 note "'UB' has been explicitly marked unavailable here"
struct __attribute__((unavailable("s"))) US {
  friend void f(struct US*);
  friend void f2(struct US*) {}
  friend void fq(struct ::US*);
  void m(struct US*);
};

struct __attribute__((unavailable("o"))) UO {
  struct I {
    friend void k(struct UO*);
    friend void kq(struct ::UO*);
  };
};

struct __attribute__((unavailable("b"))) UB {};
struct UD : UB {
  friend void g(struct UB*);
  friend void gq(struct ::UB*);
  void m(struct UB*);
  void mq(struct ::UB*);
};
