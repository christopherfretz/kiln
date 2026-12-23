int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
struct Y{ int f(){ return X<int>::m; } static inline int p=next(); static inline int q=next(); };
int main(){return Y::p*16+Y::q*4+X<int>::m;}
