import m10;
static const int v = 2;
#include "h10.h"
int f(int x) { return x; }
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", f(), in_module()); }
