constexpr int f(int); template<int N> struct A{ static constexpr int n=N; };
template<class T> int t(){ const int v=f(0); return A<v>::n; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return t<int>(); }
