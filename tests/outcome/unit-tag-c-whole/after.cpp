namespace app {
extern "C" struct { int n; } x;
int g() { return x.n; }
}
