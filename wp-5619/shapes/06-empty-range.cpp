struct E { constexpr const int *begin() const { return nullptr; } constexpr const int *end() const { return nullptr; } }; constexpr E ge{};
template <class T> int f() { int r = 0; template for (constexpr int v : ge) { r += v; } return r; }
int u = f<int>();
