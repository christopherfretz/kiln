template<class T> struct Lit { int x; constexpr Lit(int v):x(v){} };
decltype(char{Lit<int>{5}.x}) c='x';
