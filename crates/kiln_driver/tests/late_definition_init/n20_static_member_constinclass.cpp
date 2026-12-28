struct S{ static constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } inline static int m = f(0); };
int main() { return S::m; }
