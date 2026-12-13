#ifdef ALT
#import "xu.h"
#else
#include "xu.h"
#endif
void keep0();
namespace outer { void keep1();
#ifdef ALT
#include "xu.h"
#else
#import "xu.h"
#endif
}
