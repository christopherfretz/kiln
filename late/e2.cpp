constexpr int e(); struct G { int f = e(); }; static G a{}; int use() { return a.f; } constexpr int e() { return 7; }
