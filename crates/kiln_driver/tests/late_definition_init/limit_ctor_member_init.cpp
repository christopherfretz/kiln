constexpr int f(int);
template<class T> struct X{ int a; X(){ static int v=f(T()); a=v; } };
int x=X<int>().a;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return X<int>().a; }
