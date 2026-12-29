namespace N {
int f();
}
namespace __attribute__((visibility("default"))) N {
int f();
}
int g() { return N::f(); }
