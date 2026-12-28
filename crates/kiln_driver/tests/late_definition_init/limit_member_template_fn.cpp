constexpr int f(int);
struct S{ template<class T> int g(){ static int v=f(T()); return v; } };
int x=S().g<int>();
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return S().g<int>(); }
