import m2;
static int pick(long) { return 1; }
static int pick(int) { return 2; }
#include "h2.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", which(), in_module()); }
