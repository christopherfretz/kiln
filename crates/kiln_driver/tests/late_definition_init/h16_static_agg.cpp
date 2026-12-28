constexpr int f(int);
struct A{int a,b;}; int g(){ static A v={f(0),0}; return v.a; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
