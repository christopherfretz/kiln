namespace lib {
static struct { int n; } a;
static struct { int n; } b;
int f() { return a.n + b.n; }
}
