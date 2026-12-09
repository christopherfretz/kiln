// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4848):
// under clang >= 22, an elaborated-type-specifier naming an
// injected-class-name (own, enclosing, or inherited) emits the
// unavailable error on the class itself. See
// elaborated-injected-class-name.cpp for clang < 22.
//@ expect: compile-fail
//@ strict-diags
//@ requires: clang>=22
//@ diag: 30:24 error "'US' is unavailable: s"
//@ diag: 29:42 note "'US' has been explicitly marked unavailable here"
//@ diag: 31:25 error "'US' is unavailable: s"
//@ diag: 29:42 note "'US' has been explicitly marked unavailable here"
//@ diag: 32:27 error "'US' is unavailable: s"
//@ diag: 29:42 note "'US' has been explicitly marked unavailable here"
//@ diag: 38:26 error "'UO' is unavailable: o"
//@ diag: 36:42 note "'UO' has been explicitly marked unavailable here"
//@ diag: 39:29 error "'UO' is unavailable: o"
//@ diag: 36:42 note "'UO' has been explicitly marked unavailable here"
//@ diag: 44:13 error "'UB' is unavailable: b"
//@ diag: 43:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 45:24 error "'UB' is unavailable: b"
//@ diag: 43:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 46:27 error "'UB' is unavailable: b"
//@ diag: 43:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 47:17 error "'UB' is unavailable: b"
//@ diag: 43:42 note "'UB' has been explicitly marked unavailable here"
//@ diag: 48:20 error "'UB' is unavailable: b"
//@ diag: 43:42 note "'UB' has been explicitly marked unavailable here"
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
