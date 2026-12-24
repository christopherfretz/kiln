namespace N { constexpr int f(int); extern "C" { int v=f(0); } namespace { int w=f(0); } inline namespace I { int x=f(0); } constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } int y=f(0); }
int main(){ return N::v+N::w+N::x+N::y==195?5:6; }
