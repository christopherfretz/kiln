#define SELF __FILE__
#line 1 "x.h"
#ifdef ALT
#line 1 "alt.h"
#endif
#include SELF
void keep0();
namespace outer { void keep1();
#include "x.h"
}
