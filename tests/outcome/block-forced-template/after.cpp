template<class T> constexpr int t() { struct L { __attribute__((used)) static int k() { return 2; } }; return 0; }
static_assert(t<int>() == 0);
