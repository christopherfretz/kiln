constexpr int f();
struct X { int n; int a[]; };
X y = {__builtin_constant_p(f()) ? 1 : 2, {2, 3}};
constexpr int f() { return 1; }
int main() { return y.n * 10 + y.a[1]; }
