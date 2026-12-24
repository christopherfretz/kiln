constexpr int f(int);
template<class T> struct X{ struct Y{ static int m; }; }; template<class T> int X<T>::Y::m=f(T());
int x=X<int>::Y::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return X<int>::Y::m; }
