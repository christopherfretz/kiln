int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
inline int a=next(); static_assert(sizeof(X<int>::m)==4); inline int b=next(); const int* u=&X<int>::m; inline int c=next();
int main(){return a*64+b*16+c*4+X<int>::m;}
