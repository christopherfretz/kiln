struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
int f(R p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(gr);
