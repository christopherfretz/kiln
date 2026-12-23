constexpr int f(int); inline int g(){ const int v=f(0); const int*p=&v; return *p; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int main(){ return g(); }
