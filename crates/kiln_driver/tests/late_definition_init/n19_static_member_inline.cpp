constexpr int f(int);
struct S{ inline static int m = f(0); };
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return S::m; }
