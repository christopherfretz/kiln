namespace N { constexpr int f(int); int&g(){ static int v=f(0); return v; } static const int c=f(1); inline int i=f(2); thread_local int t=f(3); constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::g()+N::c+N::i+N::t==220 ? 7: 8; }
