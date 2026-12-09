template<class T> constexpr int g1(T){return 1;}
template<class T, class U> constexpr int g1(T,U){return 2;}
consteval int ap(int(*p)(int)){ return p(1); }
int z = ap(&g1<int>);
constexpr int z2 = ap(&g1<int>) + ap(g1<int>);
template<int(*P)(int)> struct X { static constexpr int v = P(3); };
int z3 = X<&g1<int>>::v + X<g1<int>>::v;
int arr[(&g1<int>)(1)];
