constexpr int f(int);
struct P{ int a,b; };
template<class T> auto t(){ static P v=P{f(0),2}; return v.a+0; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
