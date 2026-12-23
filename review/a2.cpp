int n=0; int next(){return ++n;}
template<class T> struct X{ static inline const int m=next(); };
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
inline int p=next()+0*W<int>::e;
int main(){return p*4+X<int>::m;}
