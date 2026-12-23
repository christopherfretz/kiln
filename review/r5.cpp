int n=0; int next(){return ++n;}
template<class T> struct X{ static inline const auto m=next(); };
template<class T> struct W{ X<T> x; };
inline int a=next(); W<int> w0; inline int b=next(); const int* u=&X<int>::m; inline int c=next();
int main(){return a*64+b*16+c*4+X<int>::m;}
