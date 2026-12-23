struct S {}; constexpr S gs{};
template <class T> int f() { int r = 0; S s; template for (auto v : s) { r += v; } template for (constexpr auto v : gs) { r += v; } return r; }
int u = f<int>();
