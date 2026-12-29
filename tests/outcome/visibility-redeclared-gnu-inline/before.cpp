namespace N {
int f();
}
int g() { return N::f(); }
namespace __attribute__((visibility("hidden"))) N {
extern inline __attribute__((gnu_inline)) int f() { return 1; }
}
