// a local constexpr array (destructured), and a run-time one
template <class T> int f() { int r = 0; constexpr int a[2] = {1, 2}; template for (constexpr auto x : a) { r += x; } int b[2] = {1, 2}; template for (auto &x : b) { r += x; } return r; }
int u = f<int>();
