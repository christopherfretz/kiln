// constexpr destructuring over an automatic constexpr object (C++26, P2686): 'static' is tried first
struct P { int a, b; };
template <class T> int f() { int r = 0; constexpr P p{1, 2}; template for (constexpr auto v : p) { r += v; } return r; }
int u = f<int>();
int g() { int r = 0; constexpr P p{1, 2}; template for (constexpr auto v : p) { r += v; } return r; }
