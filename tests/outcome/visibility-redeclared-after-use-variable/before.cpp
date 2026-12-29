namespace N {
extern int v;
}
int g() { return N::v; }
namespace __attribute__((visibility("hidden"))) N {
extern int v;
}
