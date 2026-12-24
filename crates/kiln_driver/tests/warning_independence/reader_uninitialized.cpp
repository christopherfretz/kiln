// args: -std=c++20
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int h(bool b) { int x; if (m) x = 1; return x; }
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
