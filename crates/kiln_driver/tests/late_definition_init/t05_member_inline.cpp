constexpr int f(int);
template<class T> struct X{ inline static int m=f(T()); };
int x = X<int>::m;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main() { return X<int>::m; }
