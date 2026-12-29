namespace N {
int f() { return 1; }
}
namespace __attribute__((visibility("hidden"))) N {
int f();
}
