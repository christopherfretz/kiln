// [basic.link]/6, [basic.link]/11: repeated `extern` variable declarations in
// the same block chain into one redeclaration group, inherit array bounds,
// check type/TLS conflicts and linkage, and link with later namespace-scope
// declarations (WP-4390).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 45:16 error "redeclaration of 'x3' with a different type: 'float' vs 'int'"
//@ diag: 44:14 note "previous declaration is here"
//@ diag: 56:7 error "redefinition of 'x4' with a different type: 'float' vs 'int'"
//@ diag: 54:14 note "previous declaration is here"
//@ diag: 62:12 error "static declaration of 'x5' follows non-static declaration"
//@ diag: 59:14 note "previous declaration is here"
//@ diag: 72:14 error "non-thread-local declaration of 't7' follows thread-local declaration"
//@ diag: 71:27 note "previous declaration is here"
//@ diag: 80:14 error "redeclaration of 'a8' with a different type: 'int[5]' vs 'int[4]'"
//@ diag: 78:16 note "previous declaration is here"
//@ diag: 85:7 error "non-extern declaration of 'x9' follows extern declaration"
//@ diag: 84:14 note "previous declaration is here"
//@ diag: 90:14 error "extern declaration of 'x10' follows non-extern declaration"
//@ diag: 89:7 note "previous definition is here"
//@ diag: 95:14 error "static declaration of 'x11' follows non-static declaration"
//@ diag: 94:14 note "previous declaration is here"
//@ diag: 100:14 error "non-static declaration of 'x12' follows static declaration"
//@ diag: 99:14 note "previous definition is here"
//@ diag: 104:14 error "declaration of block scope identifier with linkage cannot have an initializer"
//@ diag: 106:16 error "redeclaration of 'x13' with a different type: 'float' vs 'int'"
//@ diag: 105:14 note "previous declaration is here"

void f1() {
  extern int bx;
  extern int bx;
  (void)bx;
}
int bx;

void f2() {
  extern int a2[3];
  extern int a2[];
  static_assert(sizeof(a2) == 3 * sizeof(int));
}
int a2[3];

void f3() {
  extern int x3;
  extern float x3;
  extern int x3;
  int *p = &x3;
  (void)p;
}
int x3;

void f4() {
  extern int x4;
  extern int x4;
}
float x4;

void f5() {
  extern int x5;
  extern int x5;
}
static int x5;

static int x6;
void f6() {
  extern int x6;
  extern int x6;
}

void f7() {
  extern thread_local int t7;
  extern int t7;
}

void f8() {
  extern int a8[];
  {
    extern int a8[4];
  }
  extern int a8[5];
}

void f9() {
  extern int x9;
  int x9;
}

void f10() {
  int x10;
  extern int x10;
}

void f11() {
  extern int x11;
  static int x11;
}

void f12() {
  static int x12;
  extern int x12;
}

void f13() {
  extern int x13 = 1;
  extern int x13;
  extern float x13;
}

namespace N {
void fn() {
  extern int nx;
  extern int nx;
  (void)nx;
}
int nx;
}
