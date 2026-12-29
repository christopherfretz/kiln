namespace N {
int f();
}
namespace __attribute__((visibility("hidden"))) N {
int f();
}
int g() { return N::f(); }
