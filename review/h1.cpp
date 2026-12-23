int n=0; int next(){return ++n;}
template<class T> struct X{ static int m; }; template<class T> int X<T>::m=next();
inline int a=next(); inline int f(){ return X<int>::m; } inline int c=next();
int main(){return a*16+c*4+X<int>::m+0*f();}
