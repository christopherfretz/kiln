constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
struct S { char a[90]; }; static int v = __builtin_offsetof(S, a[f(3)]);
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
