#include "pre.h"
template<class T> void g() requires (true || &typeid(f<int>()) != nullptr) {}
