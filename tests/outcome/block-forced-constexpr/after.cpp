constexpr int c() { struct L { __attribute__((used)) static int k() { return 2; } }; return 0; }
static_assert(c() == 0);
