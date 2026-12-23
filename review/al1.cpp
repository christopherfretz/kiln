int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<bool B> struct eif{ using type=int; };
inline int a=next(); using U=eif<(X<int>::m,true)>::type; inline int b=next();
int main(){return a*16+b*4+X<int>::m;}
