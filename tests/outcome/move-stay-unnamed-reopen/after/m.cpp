#include "dep/dep.h"
namespace app {
namespace { int b() { return lib::a(); } }
int g() { return b(); }
}
