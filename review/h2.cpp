int n=0; int next(){return ++n;}
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=next();
inline int a=next(); struct Y{ int f(){ return X<int>::m; } static inline int p=next(); }; inline int c=next();
int main(){return a*64+Y::p*16+c*4+X<int>::m;}
