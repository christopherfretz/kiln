constexpr int f(int);
auto l=[](auto a)->int{ static int v=f(a); return v; };
int x=l(1);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return l(1); }
