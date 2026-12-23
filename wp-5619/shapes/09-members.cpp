struct P { int a, b; }; P gp{1, 2}; constexpr P cp{1, 2}; constexpr int arr[2] = {1, 2};
template <class T> int f() { int r = 0; P p{1, 2}; template for (auto v : p) { r += v; } template for (auto v : gp) { r += v; } return r; }
int u = f<int>();
template <class T> int g() { int r = 0; template for (constexpr auto v : cp) { r += v; } template for (constexpr auto v : arr) { r += v; } return r; }
int u2 = g<int>();
int h() { int r = 0; template for (constexpr auto v : cp) { r += v; } return r; }
