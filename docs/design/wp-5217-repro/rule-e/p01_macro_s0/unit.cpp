#ifdef ALT
#define HDR "alt.h"
#else
#define HDR "x.h"
#endif
#include HDR
void keep0();
namespace outer { void keep1();
#include "x.h"
}
