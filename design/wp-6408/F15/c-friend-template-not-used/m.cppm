module;
#include "k.h"
export module m;
template <class T> struct Q { friend int qq(Q &) { return 1; } int v = 0; };
export int in();
module :private;
int q() { return 0; }
int in() { K *p = new K; K *volatile q = p; return q->key(); }
