#include <cstdio>
int n=0; int next(){return ++n;}
template<class T> struct X { static int m; }; template<class T> int X<T>::m = next();
struct A { static inline int p = next(); struct B { static inline int q = next(); }; static_assert(&X<int>::m != nullptr); static inline int r = next(); };
int main(){ std::printf("p=%d q=%d m=%d r=%d\n", A::p, A::B::q, X<int>::m, A::r); }
