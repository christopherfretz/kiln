module;
static int pick(long) { return 1; }
#include "h2.h"
export module m2;
export int in_module() { return which(); }
