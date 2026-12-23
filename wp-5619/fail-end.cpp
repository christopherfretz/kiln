struct N1 { int d[2]; constexpr const int *begin() const { return d; } const int *end() const { return d + 2; } }; constexpr N1 n1{{1, 2}};
int f1() { int r = 0; template for (constexpr int v : n1) r += v; return r; }
int f2() { int r = 0; template for (auto v : n1) r += v; return r; }
struct N2 { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 3; } }; constexpr N2 n2{{1, 2}};
int f3() { int r = 0; template for (constexpr int v : n2) r += v; return r; }
struct N3 { int d[2]; constexpr const int *begin() const { return d; } void end() const {} }; constexpr N3 n3{{1, 2}};
int f4() { int r = 0; template for (constexpr int v : n3) r += v; return r; }
struct N4 { int d[2]; constexpr const int *begin() const { return d; } private: constexpr const int *end() const { return d + 2; } }; constexpr N4 n4{{1, 2}};
int f5() { int r = 0; template for (constexpr int v : n4) r += v; return r; }
template <class T> int g() { int r = 0; template for (constexpr int v : T{{1, 2}}) r += v; return r; }
int u = g<N1>() + g<N2>();
