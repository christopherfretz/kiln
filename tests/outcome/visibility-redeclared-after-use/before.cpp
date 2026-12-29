namespace N {
int f();
}
int g() { return N::f(); }
namespace __attribute__((visibility("hidden"))) N {
int f();
}
