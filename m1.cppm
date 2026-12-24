module;
namespace { struct T { char c[1]; }; }
#include "h1.h"
export module m1;
export int in_module() { return size(); }
