constexpr int f(int);
template<class T> struct X{ int g(){ static int v=f(T()); return v; } };
int x=X<int>().g();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return X<int>().g(); }
