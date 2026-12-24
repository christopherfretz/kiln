// The other unit of ../braced-element-two-units-run.cpp: the second
// template of each pair is declared, and taken, first.
#include "braced-element.h"
DEFINE(f, C(C{SIZE}), 2)
DEFINE(g, C{SIZE}, 2)
DEFINE(h, C(C{SIZE}), 2)
DEFINE(k, C(C(SIZE)), 2)
DEFINE_BOUND(b, C(C{SIZE}), 2)
P others[] = {f<int>, g<int>, h<int>, k<int>};
int other_bound = b(1);
DEFINE(f, C{C{SIZE}}, 1)
DEFINE(g, C{C{SIZE}}, 1)
DEFINE(h, C{(C{SIZE})}, 1)
DEFINE(k, C{C(SIZE)}, 1)
DEFINE_BOUND(b, C{C{SIZE}}, 1)
