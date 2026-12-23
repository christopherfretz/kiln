template <class... Ts> int f(Ts... ts) { int r = 0; template for (auto v : {ts...}) { r += v; } return r; }
int u = f(1, 2L, 'c');
template <int... Is> int g() { int r = 0; template for (constexpr int v : {Is...}) { r += v; } return r; }
int u2 = g<1, 2, 3>();
