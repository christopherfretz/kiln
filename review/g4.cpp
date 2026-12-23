int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
struct Y{ static inline int p=next(); struct Z{ static inline int z=next()+0*X<int>::m; }; static inline int q=next(); };
int main(){return Y::p*64+Y::Z::z*16+Y::q*4+X<int>::m;}
