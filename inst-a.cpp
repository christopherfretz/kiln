int fa(); int fb(); int fc(); extern int gv;
template<class T> struct A {
  friend __attribute__((visibility("hidden"))) int fa();
  friend int fb() __asm__("lab_b");
  friend __attribute__((weak)) int fc();
  friend __attribute__((visibility("hidden"))) int fd(A) { return 1; }
  friend __attribute__((visibility("hidden"))) int fe(A);
  friend __attribute__((section("zork"))) int ff(A) { return 1; }
};
A<int> a; int u = fd(a) + ff(a);
template<class T> int t() { __attribute__((visibility("hidden"))) int fa(); int fb() __asm__("lab_b"); extern __attribute__((weak)) int gv; return fa() + fb() + gv; }
int v = t<int>();
