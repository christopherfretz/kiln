struct P{ int a,b; };
constexpr int f(int);
extern int e; int look();
int early=look();
auto [x,y]=P{f(0),2};
int look(){ return x; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return early; }
