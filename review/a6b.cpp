int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
template<class T> struct W{ enum{ e=(X<T>::m,1) }; };
template<class T> struct W2{ enum{ e=W<T>::e }; };
template<class T> constexpr const int* g(){ return &X<T>::m; }
inline int p=next()+0*(g<int>()!=nullptr);
int main(){return p*4+X<int>::m;}
