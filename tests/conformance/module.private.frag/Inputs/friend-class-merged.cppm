export module mm;
export int one();
module :private;
extern "C++" {
#include "friend-class-merged.h"
}
int one() { return g(shared); }
