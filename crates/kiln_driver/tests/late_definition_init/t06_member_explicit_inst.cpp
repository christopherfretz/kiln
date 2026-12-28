constexpr int f(int);
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=f(T());
template struct X<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
