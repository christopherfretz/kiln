template <auto V> int f() { return 1; }
constexpr auto l = [] { return 1; };
int g() { return f<l>(); }
