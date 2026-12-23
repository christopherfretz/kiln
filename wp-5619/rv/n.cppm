export module m;
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } };
constexpr R gr{{3, 4}};
constexpr int f() { int r = 0; for (int v : gr) r += v; return r; }
export inline constexpr int t = f();
