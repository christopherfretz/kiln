namespace N {
int f();
}
int g() { return N::f(); }
namespace __attribute__((visibility("default"))) N {
int f();
}
