namespace lib {
static struct { int n; } a;
}
namespace app {
static struct { long n; } b;
int f() { return lib::a.n + b.n; }
}
