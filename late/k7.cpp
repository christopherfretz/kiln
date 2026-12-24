extern const int k; constexpr int id(int x) { return x; } struct G { int f = id(k); }; struct H { G g; }; static H a{}; const int k = 1;
