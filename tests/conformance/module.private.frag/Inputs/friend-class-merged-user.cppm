module;
#include "friend-class-merged.h"
export module mr;
import mm;
export Shared &make() { return shared; }
