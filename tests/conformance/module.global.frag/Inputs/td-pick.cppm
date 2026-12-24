module;
#include "td-pick.h"
#define PICK C1
#define VALUE 1
#include "td-pick.inc"
export module td_pick;
export using ::pick;
export using ::Y;
export int from_module() { return pick(Y()); }
