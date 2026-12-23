int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m; };
template<class T> const int X<T>::m=next()+0*X<T*>::m;
inline int p=next(); const int* u=&X<int>::m;
int main(){return p*16+X<int>::m*4+X<int*>::m;}
