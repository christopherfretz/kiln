constexpr int f(int);
template<class T> auto sl(){ static int v=f(T()); return v; }
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int x=sizeof(sl<int>());
int main(){ return sl<int>(); }
