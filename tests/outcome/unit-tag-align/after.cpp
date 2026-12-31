static struct alignas(16) { int x; int y; } a;
int f() { return a.x; }
