#include "dep/dep.h"
namespace app { struct There {}; }
namespace lib { inline int f() { return lib::helper(); } }
int main() { return lib::f() - 3 + lib::R{0}.v; }
