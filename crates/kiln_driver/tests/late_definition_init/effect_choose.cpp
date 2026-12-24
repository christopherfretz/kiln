constexpr int f(int); constexpr int k = 3;
int peek(); int peek(); int early = peek();
extern const int late; static int v = __builtin_choose_expr(1, late, f(1)); const int late = 10;
constexpr int f(int x) { return x + 7; }
int peek() { return v; }
int main() { return early + v; }
