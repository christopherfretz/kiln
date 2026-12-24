int a1(); int a2(); int a3(); int a4(); void a5(); void a6(); void a7(); void a8();
int b1(); int b2(); int b3(); int b4(); void b5(); void b6(); void b7(); void b8();
extern int v1, v2, v3, v4, v7, v8; extern thread_local int v9;
template<class T> int t() {
  int a1() __asm__("l1"); __attribute__((section("s2"))) int a2(); __attribute__((weak)) int a3(); __attribute__((visibility("hidden"))) int a4();
  __attribute__((constructor)) void a5(); __attribute__((destructor)) void a6(); __attribute__((used)) void a7(); __attribute__((retain)) void a8();
  extern int v1 __asm__("m1"); extern __attribute__((section("t2"))) int v2; extern __attribute__((weak)) int v3; extern __attribute__((visibility("hidden"))) int v4;
  extern __attribute__((used)) int v7; extern __attribute__((retain)) int v8; extern thread_local __attribute__((tls_model("initial-exec"))) int v9;
  return 0;
}
template<class T> struct K {
  friend int b1() __asm__("n1"); friend __attribute__((section("s2"))) int b2(); friend __attribute__((weak)) int b3(); friend __attribute__((visibility("hidden"))) int b4();
  friend __attribute__((constructor)) void b5(); friend __attribute__((destructor)) void b6(); friend __attribute__((used)) void b7(); friend __attribute__((retain)) void b8();
};
K<int> k; int u = t<int>();
