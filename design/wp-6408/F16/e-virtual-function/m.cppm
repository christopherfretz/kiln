module;
#include "k.h"
export module m;
export int in();
module :private;
struct Z { friend int zz(Z &) { return 1; } };
int in() { S s{}; return run(new C<S>, s); }
