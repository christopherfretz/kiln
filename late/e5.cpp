constexpr int e(); struct G { int f = e(); }; G a{}; constexpr int e() { return 7; }
