int n=0; int next(){return ++n;}
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=next();
inline int a=next(); int* u=&X<long>::m; inline int c=next(); int* u2=&X<int>::m; int* u3=&X<long>::m;
int main(){return a*64+c*16+X<int>::m*4+X<long>::m;}
