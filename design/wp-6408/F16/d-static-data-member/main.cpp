#include "k.h"
#include "defs.h"
import m;
#include "over.h"
extern "C" int printf(const char *, ...);
int main() { S s{}; printf("%d %d", in(), C<S>::v); return in() == 4 && C<S>::v == 4 ? 0 : 1; }
