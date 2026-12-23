constexpr int f(int);
template<class T> const int m=f(0);
int early=m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&m<int>+*&m<long>/5; }
