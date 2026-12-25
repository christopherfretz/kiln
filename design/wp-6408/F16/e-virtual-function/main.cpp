#include "k.h"
#include "defs.h"
import m;
#include "over.h"
extern "C" int printf(const char *, ...);
int main() { S s{}; printf("%d %d", in(), run(new C<S>, s)); return in() == 4 && run(new C<S>, s) == 4 ? 0 : 1; }
