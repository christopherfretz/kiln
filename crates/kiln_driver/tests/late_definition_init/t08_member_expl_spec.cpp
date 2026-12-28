constexpr int f(int);
template<class T> struct X{ static int m; }; template<> int X<int>::m=f(0);
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
