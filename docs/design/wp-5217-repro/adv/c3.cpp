#include "frame.h"
#define OPENV(...) namespace q { __VA_OPT__( } )
namespace legacy {
void keep1();
OPENV(K(~))
void a();
void other();
D(})
}
