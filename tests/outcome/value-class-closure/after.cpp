template <auto V> int f() { return 1; }
constexpr auto l = [] { return 2; };
int g() { return f<l>(); }
