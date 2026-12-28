constexpr int f(int);
template<class T> int sl(){ return [](T t)->int{ static int v=f(t); return v; }(T()); }
int x=sl<int>();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
