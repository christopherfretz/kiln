export module x;
export int local() { return 1; }
module :private;
extern "C++" {
#include "private-adl-merged.h"
}
