int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
namespace N{ inline int a=next(); const int* x=&X<int>::m; }
int main(){return N::a*4+X<int>::m;}
