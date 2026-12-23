// Nothing reads `m` before `v` is defined: `k` is started, as in g++ and as after a read. In clang it is 6 at once (WP-5804).
int run() { return 7; }
extern const int v;
static const int m = v + 1;
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int a;
struct Early { Early() { a = k; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
