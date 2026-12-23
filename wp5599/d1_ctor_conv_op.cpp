template<class T> struct Lit { int x; constexpr Lit(int v):x(v){} constexpr operator int() const {return x;} };
decltype(char{int(Lit<int>{5})}) c='x';
