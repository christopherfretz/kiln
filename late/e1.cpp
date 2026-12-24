constexpr int e(); struct G { int f = e(); }; static G a{}; constexpr int e() { return 7; }
