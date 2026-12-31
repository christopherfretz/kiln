namespace lib {
static struct { int n; } a;
}
namespace app {
static struct { int n; } b;
int f() { return lib::a.n + b.n; }
}
