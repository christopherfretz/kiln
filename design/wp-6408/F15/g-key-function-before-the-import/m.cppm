module;
#include "k.h"
export module m;
export int in();
module :private;
struct Z { friend int zz(Z &) { return 1; } };
int in() { K *p = new K; K *volatile q = p; return q->key(); }
