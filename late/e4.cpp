constexpr int e(); struct G { int f = e(); }; namespace { G a{}; } constexpr int e() { return 7; }
