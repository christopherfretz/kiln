#include "pre.h"
template<class T> void g() requires (&typeid(f<int>()) != nullptr) {} void h(){ g<int>(); }
