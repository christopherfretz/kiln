template<class T> constexpr int g1(T){return 1;}
template<class T, class U> constexpr int g1(T,U){return 2;}
bool b = &g1<int>;
void v(...);
void h(){ v(&g1<int>); if (g1<int>) {} throw &g1<int>; }
