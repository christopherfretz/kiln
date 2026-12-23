int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
template<class T,int=(X<T>::m,0)> int h(T){return 0;}
inline int p=next()+h(1L);
int main(){return p*4+X<long>::m;}
