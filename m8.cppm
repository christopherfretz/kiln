module;
namespace { struct T { char c[1]; }; }
#include "h8.h"
export module m8;
export int in_module() { T t; return f(&t); }
