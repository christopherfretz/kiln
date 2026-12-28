constexpr int f(int);
template<class T> int sl(){ thread_local int v=f(T()); return v; }
int x=sl<int>();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return sl<int>(); }
