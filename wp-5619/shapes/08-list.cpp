struct P { int a, b; };
template <class T> int f() { int r = 0; template for (auto v : {1, 2, 3}) { r += v; } template for (auto [a, b] : {P{1, 2}, P{3, 4}}) { r += a + b; } return r; }
int u = f<int>();
int g() { int r = 0; template for (constexpr int v : {1, 2, 3}) { r += v; } return r; }
