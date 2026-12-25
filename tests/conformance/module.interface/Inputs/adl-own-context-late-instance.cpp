#include "adl-own-context-late.h"
import aocl;
inline int g(Q &) { return 4; }
template <class T> int later(T &t) { return step(t); }
template int later(Q &);
