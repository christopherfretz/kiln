module;
#include "redeclared-after-using-default.h"
export module redeclared_named_first;
export namespace q {
using n::f;
}
extern "C++" {
namespace n {
int f(int, int b) { return b; }
int f(long) { return 2; }
} // namespace n
}
