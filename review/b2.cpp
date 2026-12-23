int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
struct Y{ int f(); static inline int p=next(); };
inline int a=next();
int Y::f(){ return X<int>::m; }
int main(){return Y::p*16+a*4+X<int>::m;}
