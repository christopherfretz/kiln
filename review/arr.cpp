int n=0; int next(){return ++n;}
template<class T> struct X{ static const int m[]; }; template<class T> const int X<T>::m[]={next(),2};
inline int a=next(); int s=sizeof(X<int>::m); inline int b=next(); const int* u=X<int>::m; inline int c=next();
int main(){return a*64+b*16+c*4+X<int>::m[0];}
