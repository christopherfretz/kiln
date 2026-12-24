constexpr int e(); struct G { int f = e(); }; static const G a{}; constexpr int e() { return 7; } static_assert(__builtin_constant_p(a.f)); int main() {}
