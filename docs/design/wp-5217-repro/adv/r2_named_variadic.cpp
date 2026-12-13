#include "frame.h"
#define NSN(args...) namespace q { args }
namespace legacy {
void keep1();
APPLY(SEL, NSN(,))
void a();
void other();
D(})
}
