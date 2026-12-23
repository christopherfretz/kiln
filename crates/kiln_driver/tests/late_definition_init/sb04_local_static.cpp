constexpr int f(int);
struct P{ int a,b; };
int g(){ static auto [x,y]=P{f(0),2}; return x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return g(); }
