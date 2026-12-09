consteval int sq(int x){return x*x;} int g;
template<class T> constexpr int a(T){return sq(g);}
template<class T, class U> constexpr int a(T,U){return 2;}
template<class P> P use(){ P p = &a<int>; return p; }
auto x = use<int(*)(int,long)>();
auto y = use<int(*)(int)>();
