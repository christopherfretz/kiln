namespace N {
int f();
}
namespace __attribute__((visibility("hidden"))) N {
int f() { return 1; }
}
