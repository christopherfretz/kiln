extern const int k; constexpr int id(int x) { return x; } struct G { int f = id(k); }; static int a = id(k); const int k = 1;
