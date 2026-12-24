// args: -std=c++20
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
static const int m = v + 1;
#pragma GCC diagnostic push
#pragma GCC diagnostic ignored "-Weverything"
int h() { return m + 1; }
#pragma GCC diagnostic pop
int h2() { return m + 2; }
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
