int f(); int g(); int h(); extern int v;
int u() { int f() __asm__("L"); __attribute__((section("S"), used)) int g(); return 0; }
template<class T> int t() { __attribute__((weak)) extern int v; __attribute__((visibility("hidden"))) int h(); return 0; }
int w = t<int>(); int w2 = t<char>();
template<class T> struct C { __attribute__((weak)) friend int k(); }; C<int> c;
struct D { friend __attribute__((constructor)) void m(); };
int f() { return 1; } int g() { return 1; } int h() { return 1; } int v = 1; void m() {}
__attribute__((weak)) int n(); int x() { int n(); return n(); }
template<class T> int s() { return 0; }
template<> int s<int>() { extern __attribute__((section("S2"))) int v2; return 0; }
__thread int tv; int y() { extern __thread int tv __attribute__((tls_model("initial-exec"))); return 0; }
