module;
using T = int;
#include "h7.h"
int over(int) { return 1; }
export module m7;
export int in_module() { return over(T()) * 10 + sizeof(U); }
