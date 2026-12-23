constexpr int f(int);
struct S{ template<class T> static int m; }; template<class T> int S::m=f(T());
int x=S::m<int>;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return S::m<int>; }
