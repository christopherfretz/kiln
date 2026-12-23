extern "C" int printf(const char *, ...);
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int h() { return m + 1; }
extern const int v = 4;
constexpr int c = __builtin_constant_p(m) ? 6 : 7; int k = c;
struct Early { Early() { printf("start-up %d ", *(volatile int *)&k); } };
__attribute__((init_priority(101))) Early early;
int main() { printf("main %d\n", *(volatile int *)&k); }
