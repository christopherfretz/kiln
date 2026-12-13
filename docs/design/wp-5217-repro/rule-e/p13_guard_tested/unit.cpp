#include "p.h"
#ifdef P_H
void keep0();
#endif
namespace outer { void keep1();
#include "x.h"
}
