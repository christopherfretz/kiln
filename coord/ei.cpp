#include <cstdio>
int n=0; int next(){return ++n;}
template<class T> struct X { static int m; }; template<class T> int X<T>::m = next();
#ifdef EARLY
const int* u = &X<int>::m;
#endif
int a = next(); template struct X<int>; int c = next();
int main(){ std::printf("a=%d m=%d c=%d\n", a, X<int>::m, c); }
