extern const int k; constexpr int id(int x) { return x; } struct G { int f = id(k); }; static G a[2]{}; const int k = 1;
