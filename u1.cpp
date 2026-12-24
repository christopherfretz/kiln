import m1;
namespace { struct T { char c[2]; }; }
#include "h1.h"
extern "C" int printf(const char *, ...);
int main() { printf("%d%d\n", size(), in_module()); }
