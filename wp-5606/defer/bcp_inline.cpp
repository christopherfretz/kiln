constexpr int f(int); inline int g(){ const int v=f(0); return __builtin_constant_p(v)?30:55; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
