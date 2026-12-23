#include <h.h>
int run() { return 7; }
int k = __builtin_constant_p(m) ? 6 : run();
int main() { return k; }
