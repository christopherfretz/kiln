constexpr int f(int);
template<class T> auto sl(){ return []{ static int v=f(T()); return v; }(); }
int x=sizeof(sl<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
