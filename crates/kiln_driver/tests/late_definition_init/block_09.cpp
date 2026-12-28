namespace N { constexpr int f(int); template<class T> int m=f(0); template int m<int>; template<class T> struct X{ static int s; }; template<class T> int X<T>::s=f(0); template struct X<int>; constexpr int f(int){ return __builtin_is_constant_evaluated()?30:55; } }
int main(){ return N::m<int>+N::X<int>::s; }
