int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
inline int f(){ return X<int>::m; }
inline int p=next();
int main(){return p*4+X<int>::m+0*f();}
