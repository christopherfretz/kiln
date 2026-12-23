constexpr int f(int);
template<class T> int m=f(0);
template int m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&m<int>+*&m<long>/5; }
