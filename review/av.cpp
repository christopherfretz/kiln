int n=0; int next(){return ++n;}
template<class T> const auto v=next();
inline int a=next(); inline int b=next()+0*v<int>; inline int c=next();
int main(){return a*64+b*16+c*4+v<int>;}
