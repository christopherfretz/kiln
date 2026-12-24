extern const int k; constexpr int id(int x) { return x; } struct G { int f = id(k); }; static G a{}; int use() { return a.f; } const int k = 1;
