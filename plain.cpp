#include "pre.h"
template<class T> void g() requires (true || bad<int>()) {} void h(){ g<int>(); }
