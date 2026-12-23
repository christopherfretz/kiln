int n=0; int next(){return ++n;}
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=next();
inline int a=next();
template struct X<int>;
inline int b=next();
int main(){return a*16+b*4+X<int>::m;}
