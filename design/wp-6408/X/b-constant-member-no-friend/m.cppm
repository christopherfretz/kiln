module;
#include "k.h"
export module m;
export int in();
module :private;
int in() { S s{}; return run(s); }
