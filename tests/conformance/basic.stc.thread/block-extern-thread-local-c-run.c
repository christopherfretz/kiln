// C11 6.2.4/5, 6.2.2/4 (WP-4396): block-scope `extern _Thread_local` reads
// and mutates the file-scope `_Thread_local` object, while block-scope
// `static _Thread_local` stays local to its function.
//@ expect: run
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

int loc_inc(void) {
  static _Thread_local int loc = 10;
  return ++loc;
}

int main(void) {
  if (g1() != 4) return 1;
  if (g2() != 7) return 2;
  if (g1() != 7) return 3;
  if (g3() != 9) return 4;
  if (loc_inc() != 11 || loc_inc() != 12) return 5;
  return 0;
}
