extern const int k; constexpr int id(int x) { return x; } struct G { int f = id(k); }; namespace { G a{}; } const int k = 1;
