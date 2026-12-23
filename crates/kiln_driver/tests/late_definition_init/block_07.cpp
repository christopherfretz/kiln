constexpr int f(int);
struct S { int g(){ static int v=f(0); return v; } static inline int m=f(0); friend constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } };
int main(){ return S().g()+S::m; }
