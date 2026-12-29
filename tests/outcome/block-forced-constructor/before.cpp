int g;
constexpr int c() { struct L { __attribute__((constructor)) static void k() { g = 1; } }; return 0; }
static_assert(c() == 0);
