module;
#include "friend-class-defined-later.h"
export module fcl;
export struct E;
export E &make();
export int in();

module :private;
struct E { friend int g(E &) { return 1; } } e;
E &make() { return e; }
int in() { return later(e) + Lazy<E>{}.f() + Lazy<E>::v; }
