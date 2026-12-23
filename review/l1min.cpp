int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
inline int a=next();
inline int p=next()+0*[]{ return X<int>::m; }();
inline int q=next();
int main(){return a*64+p*16+q*4+X<int>::m;}
