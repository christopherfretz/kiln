struct A{int a; constexpr A(int);}; 
static A v(0);
constexpr A::A(int):a(__builtin_is_constant_evaluated()?30:55){}
int main() { return v.a; }
