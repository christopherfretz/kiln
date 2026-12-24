constexpr int e(); struct G { int f = e(); }; static G a[2]{}; constexpr int e() { return 7; }
