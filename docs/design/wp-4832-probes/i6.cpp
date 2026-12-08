consteval int sq(int x){return x*x;} int g;
template<class T> constexpr int a(T){return sq(g);}
template<class T, class U> constexpr int a(T,U){return 2;}
int (*fa)(int) = &a<int>;
int (*fb)(int,long) = &a<int>;
consteval int ap(int(*p)(int,long)){ return p(1,2); }
int z = ap(&a<int>);
