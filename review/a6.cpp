int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
template<class T> constexpr const int* g(){ return &X<T>::m; }
inline const int* pp=(next(),g<int>()); inline int p=next();
int main(){return n>0? p*4+X<int>::m : 0;}
