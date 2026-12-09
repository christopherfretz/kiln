consteval int sq(int x){return x*x;} int g;
template<class T> constexpr int a(T){return sq(g);}
template<class P> void use(){ int (*p)(int) = &a<int>; (void)p; }
template void use<int>();
