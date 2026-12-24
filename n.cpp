struct X { static constexpr bool v = true, w = true; };
template<class T> concept C1 = T::v; template<class T> concept C2 = C1<T> && T::w;
#define PICK C1
#define TAG int
#include "n.h"
#undef PICK
#undef TAG
#define PICK C2
#define TAG long
#include "n.h"
