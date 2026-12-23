extern int x;
constexpr int work(int n) { int s = 0; for (int i = 0; i < n; ++i) s = (s * 31 + i) & 0xffff; return s; }
static_assert(work(200000) >= 0);
