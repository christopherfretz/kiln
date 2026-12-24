// args: -std=c++20
// expect: fact k dynamic
int run() { return 7; }
extern const int v;
struct S { static const int m; };
const int S::m = v + 1;
int h() { return S::m + 1; }
extern const int v = 4;
int k = __builtin_constant_p(S::m) ? 6 : run();
int main() { return k; }
