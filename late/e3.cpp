constexpr int e(); struct G { int f = e(); }; inline G a{}; constexpr int e() { return 7; }
