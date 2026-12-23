int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct Z{ static inline int k=X<int>::m; };
inline int p=next(); const int* u=&X<int>::m;
int main(){return p*4+X<int>::m;}
