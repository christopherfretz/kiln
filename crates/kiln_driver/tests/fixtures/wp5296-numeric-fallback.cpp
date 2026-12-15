// A platform definition, then an inactive user fallback.
#include <limits-fixture.h>
#if !defined(LIMIT)
#define LIMIT 0xffffffffffffffffULL
#endif
namespace legacy {
unsigned long long value() { return LIMIT; }
int stay();
}
