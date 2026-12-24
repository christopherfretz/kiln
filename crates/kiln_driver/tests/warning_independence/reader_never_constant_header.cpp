// args: -std=c++20 -Wno-error=invalid-constexpr
// expect: fact k dynamic
#include <header_constexpr.h>
int run() { return 7; }
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k + 0 * h(); }
