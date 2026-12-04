// C11 6.2.4/5, 6.2.2/4 (WP-4396): block-scope `extern _Thread_local` refers
// to the file-scope `_Thread_local` variable (with one or two block-scope
// declarations before the definition, or redeclaring a `static _Thread_local`
// variable), whereas block-scope `static _Thread_local` remains a local static
// TLS variable. Compared with clang's IR.
//@ expect: ir
//@ std: c11
int g1(void) {
  extern _Thread_local int t1;
  return t1;
}
int g2(void) {
  extern _Thread_local int t1;
  t1 += 3;
  return t1;
}
_Thread_local int t1 = 4;

static _Thread_local int t2 = 9;
int g3(void) {
  extern _Thread_local int t2;
  return t2;
}

int g4(void) {
  extern _Thread_local int t_ext;
  return t_ext;
}

int local_tls(void) {
  static _Thread_local int loc = 7;
  return loc;
}
