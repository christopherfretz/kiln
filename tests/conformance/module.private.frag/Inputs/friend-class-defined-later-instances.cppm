module;
#include "friend-class-defined-later.h"
#include "friend-class-defined-later-class.h"
#include "friend-class-defined-later-definitions.h"
E &make() { static E e; return e; }
export module fcl_instances;
template int later(E &);
template struct Lazy<E>;
