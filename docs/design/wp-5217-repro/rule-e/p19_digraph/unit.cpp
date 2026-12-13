#include "x.h"
void keep0();
namespace outer { void keep1();
#ifdef ALT
#undef X_H
%:include "x.h"
#endif
}
