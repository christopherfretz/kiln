struct Y { static constexpr bool v = true, w = false; };
#define CLAUSE T::v
#define TAG int
#include "k.h"
#undef CLAUSE
#undef TAG
#define CLAUSE T::v || T::w
#define TAG long
#include "k.h"
int i = f(Y(), 1); int p = f(Y(), 1L);
