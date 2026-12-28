constexpr int f(int);
template<class T> thread_local int m=f(T());
int x=m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return m<int>; }
