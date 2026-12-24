#include "pre.h"
template<class T> void g() requires (true || &typeid(f<T>()) != nullptr) {} void h(){ g<int>(); }
