consteval int sq(int x){return x*x;} int g;
template<class T> constexpr int a(T){return sq(g);}
template<class P> int use(int n){ return a<int>(n); }
template int use<int>(int);
