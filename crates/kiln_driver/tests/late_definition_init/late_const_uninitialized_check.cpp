// The read is in a function that a warning about uninitialized variables walks.
int run() { return 7; }
extern const int v;
static const int m = v + 1;
int q() { int x; if (m) x = 1; return x; }
extern const int v = 4;
int k = __builtin_constant_p(m) ? 6 : run();
int a;
struct Early { Early() { a = k; } };
__attribute__((init_priority(101))) Early at_start;
int main() { return a; }
