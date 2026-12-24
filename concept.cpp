#include "pre.h"
template<class T> concept C = true || &typeid(f<int>()) != nullptr; static_assert(C<int>);
