// C23 6.2.2/4, 6.2.7/2: repeated `extern` variable declarations in the same
// block chain into one redeclaration group, inherit array bounds, check
// type/TLS conflicts and linkage, and link with later file-scope declarations
// (WP-4390).
//@ expect: compile-fail
//@ strict-diags
//@ diag: 42:16 error "redeclaration of 'x3' with a different type: 'float' vs 'int'"
//@ diag: 41:14 note "previous declaration is here"
//@ diag: 53:7 error "redefinition of 'x4' with a different type: 'float' vs 'int'"
//@ diag: 51:14 note "previous declaration is here"
//@ diag: 59:12 error "static declaration of 'x5' follows non-static declaration"
//@ diag: 56:14 note "previous declaration is here"
//@ diag: 69:14 error "non-thread-local declaration of 't7' follows thread-local declaration"
//@ diag: 68:28 note "previous declaration is here"
//@ diag: 77:14 error "redeclaration of 'a8' with a different type: 'int[5]' vs 'int[4]'"
//@ diag: 75:16 note "previous declaration is here"
//@ diag: 82:7 error "non-extern declaration of 'x9' follows extern declaration"
//@ diag: 81:14 note "previous declaration is here"
//@ diag: 87:14 error "extern declaration of 'x10' follows non-extern declaration"
//@ diag: 86:7 note "previous definition is here"
//@ diag: 92:14 error "static declaration of 'x11' follows non-static declaration"
//@ diag: 91:14 note "previous declaration is here"
//@ diag: 97:14 error "non-static declaration of 'x12' follows static declaration"
//@ diag: 96:14 note "previous definition is here"

void f1(void) {
  extern int bx;
  extern int bx;
  (void)bx;
}
int bx;

void f2(void) {
  extern int a2[3];
  extern int a2[];
  _Static_assert(sizeof(a2) == 3 * sizeof(int), "");
}
int a2[3];

void f3(void) {
  extern int x3;
  extern float x3;
  extern int x3;
  int *p = &x3;
  (void)p;
}
int x3;

void f4(void) {
  extern int x4;
  extern int x4;
}
float x4;

void f5(void) {
  extern int x5;
  extern int x5;
}
static int x5;

static int x6;
void f6(void) {
  extern int x6;
  extern int x6;
}

void f7(void) {
  extern _Thread_local int t7;
  extern int t7;
}

void f8(void) {
  extern int a8[];
  {
    extern int a8[4];
  }
  extern int a8[5];
}

void f9(void) {
  extern int x9;
  int x9;
}

void f10(void) {
  int x10;
  extern int x10;
}

void f11(void) {
  extern int x11;
  static int x11;
}

void f12(void) {
  static int x12;
  extern int x12;
}
