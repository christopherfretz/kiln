namespace N { constexpr int f(int); struct P{int a,b;}; auto [a,b]=P{f(0),1}; inline int&g(){ static int v=f(0); return v; } int&h(){ static thread_local int v=f(0); return v; } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::a+N::g()+N::h()==165?5:6; }
