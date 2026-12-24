constexpr int e(); struct G { int f = e(); }; static int a = e(); constexpr int e() { return 7; }
