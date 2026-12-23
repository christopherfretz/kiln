int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; }; template<class T> const int X<T>::m=next();
inline int a=next(), b=next()+0*X<int>::m;
int main(){return a*16+b*4+X<int>::m;}
