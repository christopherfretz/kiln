// `h` reads `m` before `v` is defined and `k`, defined after `v`, asks about `m`.
// clang keeps the failure of `m` and starts `k`: 0 at first. Under -w kiln tries `m` again: 6 (WP-5804).
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int h() { return m + 1; }
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int a;
struct Early { Early() { a = k; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
