module;
#include "v.h"
export module m;
export struct S { int x; };
export inline const S s = {__builtin_constant_p(v) ? 1 : 3};
export inline const int a[1] = {__builtin_constant_p(v) ? 1 : 3};
export inline const int i = __builtin_constant_p(v) ? 1 : 3;
