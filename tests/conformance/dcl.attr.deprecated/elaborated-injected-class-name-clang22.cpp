// [dcl.attr.deprecated]/4, [class.qual], [class.friend] (WP-4848):
// under clang >= 22, an elaborated-type-specifier naming an
// injected-class-name (own, enclosing, inherited, or class-qualified)
// diagnoses deprecation on the class itself. See
// elaborated-injected-class-name.cpp for clang < 22.
//@ expect: compile-ok
//@ strict-diags
//@ requires: clang>=22
//@ diag: 76:24 warning "'DS' is deprecated: s"
//@ diag: 75:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 77:25 warning "'DS' is deprecated: s"
//@ diag: 75:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 78:38 warning "'DS' is deprecated: s"
//@ diag: 75:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 79:27 warning "'DS' is deprecated: s"
//@ diag: 75:10 note "'DS' has been explicitly marked deprecated here"
//@ diag: 86:26 warning "'O' is deprecated: o"
//@ diag: 84:10 note "'O' has been explicitly marked deprecated here"
//@ diag: 87:29 warning "'O' is deprecated: o"
//@ diag: 84:10 note "'O' has been explicitly marked deprecated here"
//@ diag: 93:12 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 94:24 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 95:37 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 96:27 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 97:17 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 98:20 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 101:38 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 103:18 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 105:24 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 106:17 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 109:12 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 110:14 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 116:15 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 117:17 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 119:21 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 122:18 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 124:27 warning "'S' is deprecated: ns"
//@ diag: 123:12 note "'S' has been explicitly marked deprecated here"
//@ diag: 125:31 warning "'S' is deprecated: ns"
//@ diag: 123:12 note "'S' has been explicitly marked deprecated here"
//@ diag: 128:14 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 129:28 warning "'B' is deprecated: b"
//@ diag: 92:10 note "'B' has been explicitly marked deprecated here"
//@ diag: 134:17 warning "'Inner' is deprecated: m"
//@ diag: 133:12 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 135:25 warning "'Inner' is deprecated: m"
//@ diag: 133:12 note "'Inner' has been explicitly marked deprecated here"
//@ diag: 140:25 warning "'TS' is deprecated: t"
//@ diag: 139:10 note "'TS' has been explicitly marked deprecated here"
//@ diag: 143:1 warning "'TS<int>' is deprecated: t"
//@ diag: 139:10 note "'TS<int>' has been explicitly marked deprecated here"
//@ diag: 147:13 warning "'TB<int>' is deprecated: tb"
//@ diag: 146:10 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 148:25 warning "'TB<int>' is deprecated: tb"
//@ diag: 146:10 note "'TB<int>' has been explicitly marked deprecated here"
//@ diag: 149:17 warning "'TB<int>' is deprecated: tb"
//@ diag: 146:10 note "'TB<int>' has been explicitly marked deprecated here"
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
