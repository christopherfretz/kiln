#include "usr.h"
extern "C" int printf(const char *, ...);
int run() { return 7; }
int k = __builtin_constant_p(m) ? 6 : run();
struct Early { Early() { printf("start-up %d ", *(volatile int *)&k); } };
__attribute__((init_priority(101))) Early early;
int main() { return printf("main %d\n", *(volatile int *)&k) * 0 + 0 * h(); }
