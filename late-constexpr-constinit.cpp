constexpr int e(); struct G { int f = e(); }; constinit G a{}; constexpr int e() { return 7; } int main() {}
