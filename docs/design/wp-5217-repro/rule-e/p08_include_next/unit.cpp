#ifdef ALT
#include "a/w.h"
#else
#include <w.h>
#endif
void keep0();
namespace outer { void keep1();
#include "b/w.h"
}
