int n=0; int next(){return ++n;}
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=next();
inline int a=next(); template<class T> int tf(){ return X<int>::m; } inline int c=next(); int* u=&X<int>::m; inline int d=next();
int main(){return a*64+c*16+d*4+X<int>::m;}
