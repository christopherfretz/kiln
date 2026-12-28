constexpr int f(int);
template<class T> auto t(){ auto l=[]{ static int v=f(0); return v; }; return l(); }
int early=sizeof(t<long>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
