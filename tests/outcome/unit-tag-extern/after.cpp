namespace app {
extern struct { int a; } x;
decltype(x) x;
int f() { return x.a; }
}
