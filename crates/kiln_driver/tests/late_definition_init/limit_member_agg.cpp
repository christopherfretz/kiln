constexpr int f(int);
template<class T> struct P{ T a,b; }; template<class T> struct X{ static P<T> m; }; template<class T> P<T> X<T>::m={f(T()),1};
int x=X<int>::m.a;
constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; }
int main(){ return X<int>::m.a; }
