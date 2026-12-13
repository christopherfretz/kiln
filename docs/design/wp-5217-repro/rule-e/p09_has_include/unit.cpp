#if __has_include("alt_present.h")
#include "alt_present.h"
#else
#include "x.h"
#endif
void keep0();
namespace outer { void keep1();
#include "x.h"
}
