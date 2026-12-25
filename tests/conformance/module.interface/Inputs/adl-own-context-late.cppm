module;
#include "adl-own-context-late.h"
export module aocl;
export extern "C++" template <class T> int step(T &t) { return g(t); }
export inline int in() { Q q{}; return later(q); }
