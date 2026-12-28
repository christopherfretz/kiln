constexpr int f(int);
struct P{int a;}; template<class T> auto t(){ static P v{f(0)}; return v.a; }
int early=sizeof(t<long>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
