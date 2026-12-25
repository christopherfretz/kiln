#include "k.h"
#include "defs.h"
import m;
#include "over.h"
extern "C" int printf(const char *, ...);
int main() { S s{}; printf("%d %d", in(), C<S>().f(s)); return in() == 4 && C<S>().f(s) == 4 ? 0 : 1; }
