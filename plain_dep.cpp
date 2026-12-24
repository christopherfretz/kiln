#include "pre.h"
template<class T> void g() requires (true || bad<T>()) {} void h(){ g<int>(); }
