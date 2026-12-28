constexpr int f(int);
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=f(0);
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return *&X<int>::m+*&X<long>::m/5; }
