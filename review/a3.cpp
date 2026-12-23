int n=0; int next(){return ++n;}
template<class T> const int v=next();
template<class T> struct W{ enum{ e=(v<T>,1) }; };
inline int p=next()+0*W<int>::e;
int main(){return p*4+v<int>;}
