#include <cstdio>
int n=0; int next(){return ++n;}
template<class T> struct X { static int m; }; template<class T> int X<T>::m = next();
inline int a = next(); template struct X<int>; inline int b = next(); template int X<long>::m; inline int c = next();
int main(){ std::printf("a=%d Xint=%d b=%d Xlong=%d c=%d\n", a, X<int>::m, b, X<long>::m, c); }
