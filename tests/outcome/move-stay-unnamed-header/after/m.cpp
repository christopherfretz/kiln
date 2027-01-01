#include "dep/dep.h"
namespace app { struct There {}; }
namespace app { inline int f() { return 3; } }
int main() { return app::f() - 3 + lib::R{0}.v; }
