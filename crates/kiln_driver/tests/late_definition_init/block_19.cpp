namespace N { struct D{ int x; constexpr D(int a):x(a){} ~D(){} }; constexpr int f(int); static D d{f(0)}; D e{f(0)}; constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::d.x+N::e.x; }
