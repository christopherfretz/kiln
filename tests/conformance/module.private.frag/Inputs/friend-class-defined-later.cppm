module;
#include "friend-class-defined-later.h"
export module fcl;
export int in();

module :private;
extern "C++" {
#include "friend-class-defined-later-class.h"
}
int in() { E e; return later(e) + Lazy<E>{}.f() + Lazy<E>::v; }
