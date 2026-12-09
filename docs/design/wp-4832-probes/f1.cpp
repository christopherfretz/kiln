consteval int sq(int x){return x*x;} int g; template<class T> constexpr int a(T){return sq(g);} int (*fa)(int) = &a<int>;
