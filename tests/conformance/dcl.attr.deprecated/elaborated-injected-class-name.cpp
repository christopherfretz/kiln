// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4848):
// under clang < 22, an elaborated-type-specifier naming an
// injected-class-name (own, enclosing, inherited, or class-qualified)
// resolves to the attribute-less implicit record and emits no
// deprecation warning, whereas namespace-qualified names and member
// classes still warn. See elaborated-injected-class-name-clang22.cpp
// for clang >= 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang<22
//@ diag: 45:27 warning "'DS' is deprecated: s"
//@ diag: 41:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 53:29 warning "'O' is deprecated: o"
//@ diag: 50:10 note "'O' has been explicitly marked deprecated here"
//@ diag: 59:12 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 62:27 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 64:20 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 69:18 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 76:14 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 82:15 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 88:18 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 91:31 warning "'S' is deprecated: ns"
//@ diag: 89:12 note "'S' has been explicitly marked deprecated here"
//@ diag: 94:14 warning "'B' is deprecated: b"
//@ diag: 58:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 100:17 warning "'Inner' is deprecated: m"
//@ diag: 99:12 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 101:25 warning "'Inner' is deprecated: m"
//@ diag: 99:12 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 109:1 warning "'TS<int>' is deprecated: t"
//@ diag: 105:10 note "'TS<int>' has been explicitly marked deprecated here"
//@ diag: 113:13 warning "'TB<int>' is deprecated: tb"
//@ diag: 112:10 note "'TB<int>' has been explicitly marked deprecated here"
struct [[deprecated("s")]] DS {
  friend void f(struct DS*);
  friend void f2(struct DS*) {}
  friend void f_qual_self(struct DS::DS*);
  friend void fq(struct ::DS*);
  void m(struct DS*);
  void mq(struct ::DS*);
};

struct [[deprecated("o")]] O {
  struct I {
    friend void k(struct O*);
    friend void kq(struct ::O*);
    void m(struct O*);
  };
};

struct [[deprecated("b")]] B {};
struct D : B {
  friend void g(struct B*);
  friend void g_qual_self(struct D::B*);
  friend void gq(struct ::B*);
  void m(struct B*);
  void mq(struct ::B*);
};

void outside_qual_injected(struct D::B*);

struct DHidden : B {
  int B;
  friend void g(struct B*);
  void m(struct B*);
  void body() {
    int B = 0;
    struct B* p = nullptr;
    struct ::B* q = nullptr;
    (void)p;
    (void)q;
  }
};

struct DOut : B {
  void m(struct B*);
};
void DOut::m(struct B*) {}

namespace N {
  void ng(struct B*);
  struct [[deprecated("ns")]] S {
    friend void nf(struct S*);
    friend void nfq(struct N::S*);
  };
}
struct DNs : B {
  friend void N::ng(struct B*);
};

struct Outer {
  struct [[deprecated("m")]] Inner {};
  void m(struct Inner*);
  friend void mf(struct Inner*);
};

template<class T>
struct [[deprecated("t")]] TS {
  friend void tf(struct TS*);
  void m(struct TS*);
};
TS<int> ts_inst;

template<class T>
struct [[deprecated("tb")]] TB {};
struct TD : TB<int> {
  friend void tg(struct TB*);
  void m(struct TB*);
};
