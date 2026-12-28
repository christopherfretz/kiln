constexpr int f(int);
constexpr int g(int x){ return f(x); }
int v = g(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return v; }
