#include <cstdio>
int n=0; int next(){return ++n;}
template<class T> struct X { static int m; }; template<class T> int X<T>::m = next();
namespace N { inline int a = next(); }  inline int b = next();  namespace N { static_assert(&X<int>::m != nullptr); }  inline int c = next();
int main(){ std::printf("a=%d b=%d m=%d c=%d\n", N::a, b, X<int>::m, c); }
