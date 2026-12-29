namespace N {
int f();
}
namespace __attribute__((visibility("hidden"))) N {
extern inline __attribute__((gnu_inline)) int f() { return 1; }
}
int g() { return N::f(); }
