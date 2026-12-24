constexpr int e(); struct G { int f = e(); }; struct H { G g; }; static H a{}; constexpr int e() { return 7; }
