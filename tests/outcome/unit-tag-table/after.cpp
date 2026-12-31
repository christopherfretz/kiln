namespace app {
static struct { int a; int b; } table[4];
void f() { table[0].a = 1; }
}
