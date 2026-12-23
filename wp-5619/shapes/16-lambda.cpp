struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { auto l = [](auto x) { int r = x; template for (constexpr int v : gr) { r += v; } return r; }; return l(1); }
int u = f<int>();
