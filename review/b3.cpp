int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
struct Y{ struct Z; static inline int p=next(); };
inline int a=next();
struct Y::Z{ static inline int z=next()+0*X<int>::m; };
int main(){return Y::p*64+a*16+Y::Z::z*4+X<int>::m;}
