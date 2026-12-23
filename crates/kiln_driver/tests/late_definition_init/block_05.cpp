namespace A { namespace B { constexpr int f(int); int v=f(0); } namespace B { constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } } int w=B::f(0); }
int main(){ return A::B::v; }
