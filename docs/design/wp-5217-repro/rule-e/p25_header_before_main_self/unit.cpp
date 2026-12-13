#include "x.h"
void keep0();
#if defined(ALT) && !defined(INNER)
#define INNER
namespace outer {
#include __FILE__
}
#endif
