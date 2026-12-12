// The second unit of pattern-friend-static-two-units-run.cpp.
#include "pattern-friend-static.h"
static int seen;
static void fresh(int x) { seen = x; }
int other() { fresh(2); return seen; }
