namespace lib {
static struct { int n; } a;
}
namespace app {
static decltype(lib::a) b;
int f() { return lib::a.n + b.n; }
}
