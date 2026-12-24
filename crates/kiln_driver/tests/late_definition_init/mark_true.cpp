// The mark is right: `h` reads `m` before `v` is defined, and `t<int>` is started, as in clang (WP-5804).
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int h() { return m + 1; }
template <class T> int t = __builtin_constant_p(m) ? 6 : run();
int *use = &t<int>;
extern const int v = 4;
int a;
struct Early { Early() { a = t<int>; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a + 7; }  // not `*use`: the optimizer makes it 6, in clang too
