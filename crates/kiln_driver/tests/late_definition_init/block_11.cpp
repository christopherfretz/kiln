namespace N { constexpr int f(int); struct S { static int m; int g(); }; int S::m=f(0); int S::g(){ static int l=f(0); return l; } __attribute__((used)) static int u=f(0); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::S::m+N::S().g(); }
