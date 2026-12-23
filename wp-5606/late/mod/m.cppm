export module m;
constexpr int f(int);
export inline int rv(){ const int v=f(0); return v; }
export inline int plus(){ const int v=f(0); return +v; }
export inline int bcp(){ const int v=f(0); return __builtin_constant_p(v)?30:55; }
export template<class T> auto t(){ const int v=f(0); return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
