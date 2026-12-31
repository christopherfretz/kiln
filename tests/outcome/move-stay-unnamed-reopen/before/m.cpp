#include "dep/dep.h"
namespace lib {
namespace { int b() { return a(); } }
int g() { return b(); }
}
