constexpr int f(int); template<int N> struct A{ static constexpr int n=N; };
template<class T> auto t(){ const int v=f(0); if constexpr(__is_same(T,long)) return A<v>::n; else return +v; }
int early=sizeof(t<int>());
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>()+t<long>()/5; }
