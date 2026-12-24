module;
namespace { struct T { char c[1]; }; }
#include "h9.h"
export module m9;
export int in_module() { return S<T>::v; }
